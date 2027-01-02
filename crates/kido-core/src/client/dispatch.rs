use std::any::TypeId;
use std::collections::HashMap;
use std::panic::AssertUnwindSafe;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use futures_util::FutureExt;
use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc};
use tokio::task::JoinSet;
use tokio::time::{Instant, sleep, timeout, timeout_at};

use super::answers::SHOW;
use super::prefixes::UnknownHook;
use super::{Client, ErrorContext, GRACE, Task, prefix};
use crate::app_event::{Emitted, GuildWatch};
use crate::cache::{Caches, Old, Projection};
use crate::context::{BaseContext, Origin, ResponseError};
use crate::cooldown;
use crate::denied::Denied;
use crate::gateway::{AnyEvent, Incoming};
use crate::handler::State;
use crate::middleware::Flow;
use crate::model::event::{Event, EventKind, GuildAuditLogEntryCreate, InteractionCreate, MessageCreate};
use crate::model::*;
use crate::signature::{self, Verdict};
use crate::{BoxFuture, Error, Result};

/// A handler for one kind of event.
pub(super) type EventHandler<S> = Arc<dyn Fn(Client<S>, AnyEvent) -> BoxFuture<'static, Result> + Send + Sync>;
/// Reads what an event is about to change, and returns the handler with that in it, if it wants the event.
pub(super) type OldHandler<S> =
    Box<dyn for<'a> Fn(&'a Client<S>, &'a Incoming) -> BoxFuture<'a, Option<Ready>> + Send + Sync>;
type Ready = Box<dyn FnOnce() -> BoxFuture<'static, Result> + Send>;
pub(super) type GlobalMiddleware<S> = for<'a> fn(&'a BaseContext<S>) -> BoxFuture<'a, Result<Flow>>;
pub(super) type Switch<S> = Box<dyn Fn(BaseContext<S>) -> BoxFuture<'static, Result<bool>> + Send + Sync>;
pub(super) type ErrorHook<S> = Box<dyn Fn(ErrorContext<S>, Error) -> BoxFuture<'static, ()> + Send + Sync>;

pub(super) type FinishHook<S> = Box<dyn Fn(BaseContext<S>, Finished) -> BoxFuture<'static, ()> + Send + Sync>;

pub(super) type OtherHook<S> = Arc<dyn Fn(BaseContext<S>) -> BoxFuture<'static, Result> + Send + Sync>;

/// Discord waits 3 seconds for the first answer. The rest is for the way there.
const SLOW: Duration = Duration::from_secs(2);
/// How long the next guild may take while a shard starts. Others have an outage.
const LOADING: Duration = Duration::from_secs(10);

/// How a command, component or modal ended, for [`ClientBuilder::on_finish`](super::ClientBuilder::on_finish).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Finished {
    /// Whether it ran.
    pub ending: Ending,
    /// How long it took, with all checks and requests.
    pub duration: Duration,
}

/// What became of a command, component or modal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
#[repr(u8)]
pub enum Ending {
    /// A check stopped it, or its options were wrong.
    Stopped = 0,
    /// It ran to its end.
    Ran = 1,
    /// It returned an error or panicked, or a check did.
    Failed = 2,
    /// It took longer than its `timeout`.
    TimedOut = 3,
}

/// A handler that polls for longer than this without waiting would hold up the events behind it.
const LONG: Duration = Duration::from_micros(200);
/// How many times such a handler gets a task from the start, until it has another chance.
const APART: u32 = 1000;

/// A handler for an event and how it behaved.
pub(super) struct Listener<S> {
    run: EventHandler<S>,
    /// How many more times it starts in a task of its own.
    apart: AtomicU32,
}

impl<S> From<EventHandler<S>> for Listener<S> {
    fn from(run: EventHandler<S>) -> Self {
        Self { run, apart: AtomicU32::new(0) }
    }
}

/// What to do with events. All shards share it.
pub(super) struct Dispatch<S> {
    /// Handlers by event, indexed by [`EventKind`].
    pub events: Vec<Vec<Listener<S>>>,
    /// The same for handlers that want to know what was there before.
    pub with_old: Vec<Vec<OldHandler<S>>>,
    /// Handlers for events of the bot itself, by type.
    pub app_events: HashMap<TypeId, Vec<EventHandler<S>>>,
    pub middleware: Vec<GlobalMiddleware<S>>,
    /// What decides whether a command is on.
    pub switches: Vec<Switch<S>>,
    pub on_error: ErrorHook<S>,
    /// What to do with a prefix command that does not exist.
    pub on_unknown: Option<UnknownHook<S>>,
    /// Whether to answer clicks and forms that nothing handles.
    pub answer_expired: bool,
    /// Whether to show "thinking" for slow handlers.
    pub auto_defer: bool,
    /// Whether middleware runs before suggestions.
    pub check_autocomplete: bool,
    /// What handles commands that the bot has no type for.
    pub on_other: Option<OtherHook<S>>,
    /// What runs after every handler.
    pub on_finish: Vec<FinishHook<S>>,
    /// Limits how many handlers run at once.
    pub slots: Arc<Semaphore>,
}

/// Turns a typed handler into one for any event.
pub(super) fn erase<S, E, F, Fut>(handler: F) -> EventHandler<S>
where
    S: State,
    E: Event,
    F: Fn(Client<S>, Arc<E>) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = Result> + Send + 'static,
{
    let handler = Arc::new(handler);
    Arc::new(move |client, event| match event.downcast::<E>() {
        Ok(event) => {
            let handler = handler.clone();
            // This runs in the task that hands out events, so even the first part of the handler has to wait.
            Box::pin(async move { handler(client, event).await })
        }
        Err(_) => Box::pin(async { Ok(()) }),
    })
}

/// How to read it. `None` if the handler does not want the event.
pub(super) type ReadOld<P> = for<'a> fn(&'a Caches, &'a Incoming) -> BoxFuture<'a, Option<Old<P>>>;

/// The same for a handler that gets what the cache knew before.
pub(super) fn erase_with_old<S, E, P, F, Fut>(read: ReadOld<P>, handler: F) -> OldHandler<S>
where
    S: State,
    E: Event,
    P: Projection,
    F: Fn(Client<S>, Arc<E>, Old<P>) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = Result> + Send + 'static,
{
    let handler = Arc::new(handler);
    Box::new(move |client, incoming| {
        let handler = handler.clone();
        Box::pin(async move {
            let old = read(client.cache(), incoming).await?;
            let (client, event) = (client.clone(), incoming.event.clone().downcast::<E>());
            let ready: Ready = Box::new(move || match event {
                Ok(event) => Box::pin(handler(client, event, old)),
                Err(_) => Box::pin(async { Ok(()) }),
            });
            Some(ready)
        })
    })
}

/// Handles the events of one shard in order. Handlers run on their own, so a slow one blocks nothing.
pub(super) async fn run<S: State>(
    client: Client<S>,
    dispatch: Arc<Dispatch<S>>,
    shard: u32,
    mut events: mpsc::Receiver<Incoming>,
) {
    let mut running = JoinSet::new();
    let (mut guilds, mut loaded_by) = (GuildWatch::default(), None);
    loop {
        let incoming = match loaded_by.filter(|_| guilds.is_loading()) {
            None => events.recv().await,
            Some(until) => match timeout_at(until, events.recv()).await {
                Ok(incoming) => incoming,
                Err(_) => {
                    // Guilds with an outage do not come at all.
                    let loaded = client.loaded(shard, guilds.give_up());
                    dispatch.emitted(&client, &mut running, loaded).await;
                    continue;
                }
            },
        };
        let Some(incoming) = incoming else { break };
        let mut with_old = Vec::new();
        for handler in dispatch.with_old.get(incoming.kind as usize).into_iter().flatten() {
            with_old.extend(handler(&client, &incoming).await);
        }
        client.cache().update(&incoming).await;
        let Incoming { kind, event } = incoming;
        let (meaning, loaded) = guilds.read(kind, &event);
        if guilds.is_loading() {
            loaded_by = Some(Instant::now() + LOADING);
        }
        if let Some(meaning) = meaning {
            dispatch.emitted(&client, &mut running, meaning).await;
        }
        if loaded {
            dispatch.emitted(&client, &mut running, client.loaded(shard, Vec::new())).await;
        }
        if let Some(entry) = event.downcast_ref::<GuildAuditLogEntryCreate>() {
            client.shared().trail.add(entry);
        }
        let collectors = &client.shared().collectors;
        if collectors.collecting.has(kind) {
            collectors.events.offer_all(&(kind, event.clone()));
        }
        if kind == EventKind::InteractionCreate {
            if let Ok(interaction) = event.clone().downcast::<InteractionCreate>()
                && let Some(task) = dispatch.interaction(&client, interaction)
            {
                dispatch.spawn(&mut running, task).await;
            }
        } else if kind == EventKind::MessageCreate
            && let Ok(message) = event.clone().downcast::<MessageCreate>()
            && let Some(task) = prefix::command(&client, &dispatch, message)
        {
            dispatch.spawn(&mut running, task).await;
        }
        if let Some(task) = prefix::afterwards(&client, &dispatch, kind, &event) {
            dispatch.spawn(&mut running, task).await;
        }
        for handler in dispatch.events.get(kind as usize).into_iter().flatten() {
            dispatch.listen(&client, &mut running, handler, kind, &event).await;
        }
        for handler in with_old {
            dispatch.spawn(&mut running, dispatch.handle(&client, kind.name(), async move { handler().await })).await;
        }
        while running.try_join_next().is_some() {}
    }
    if timeout(GRACE, async { while running.join_next().await.is_some() {} }).await.is_err() {
        tracing::warn!(handlers = running.len(), "stopped handlers that did not finish in time");
    }
}

/// Runs what [`Client::spawn`] is given. Dropping this at the end stops what is left.
pub(super) async fn run_tasks<S: State>(
    client: Client<S>,
    dispatch: Arc<Dispatch<S>>,
    mut tasks: mpsc::UnboundedReceiver<Task>,
) {
    let mut running = JoinSet::new();
    loop {
        tokio::select! {
            () = client.stopping() => break,
            Some(task) = tasks.recv() => match task {
                Task::Work(name, work) => {
                    let (client, dispatch) = (client.clone(), dispatch.clone());
                    running.spawn(async move {
                        let result = catch_panic(work).await;
                        dispatch.report(client, None, &name, result).await;
                    });
                }
                Task::Event(event) => dispatch.emitted(&client, &mut running, event).await,
            },
            Some(_) = running.join_next() => {}
        }
    }
}

/// Turns a panic in a handler into an error, so the user still gets an answer.
pub(crate) async fn catch_panic<T>(handler: impl Future<Output = Result<T>>) -> Result<T> {
    AssertUnwindSafe(handler).catch_unwind().await.unwrap_or_else(|panic| {
        let text = panic.downcast_ref::<&str>().copied().or_else(|| panic.downcast_ref::<String>().map(String::as_str));
        Err(format!("the handler panicked: {}", text.unwrap_or("no message")).into())
    })
}

impl<S: State> Dispatch<S> {
    /// Waits until another handler may run. Only an error if the bot is gone, which changes nothing.
    async fn slot(&self) -> Option<OwnedSemaphorePermit> {
        match self.slots.clone().try_acquire_owned() {
            Ok(slot) => Some(slot),
            Err(_) => {
                tracing::warn!("the most handlers allowed are running, new events wait");
                self.slots.clone().acquire_owned().await.ok()
            }
        }
    }

    async fn spawn(&self, running: &mut JoinSet<()>, task: BoxFuture<'static, ()>) {
        let slot = self.slot().await;
        running.spawn(async move {
            let _slot = slot;
            task.await;
        });
    }

    /// Runs an event handler. Most only look at the event and finish at once, so it gets a task when it
    /// starts to wait, not before.
    async fn listen(
        self: &Arc<Self>,
        client: &Client<S>,
        running: &mut JoinSet<()>,
        listener: &Listener<S>,
        kind: EventKind,
        event: &AnyEvent,
    ) {
        // Taken before the handler starts. One that holds something others wait for must not wait for them.
        let slot = self.slot().await;
        let mut handled = (listener.run)(client.clone(), event.clone());
        let apart = listener.apart.load(Ordering::Relaxed);
        if apart == 0 {
            let started = Instant::now();
            let finished = catch_panic(&mut handled).now_or_never();
            if started.elapsed() > LONG {
                listener.apart.store(APART, Ordering::Relaxed);
            }
            match finished {
                Some(Ok(())) => return,
                Some(Err(error)) => handled = Box::pin(async { Err(error) }),
                None => {}
            }
        } else {
            listener.apart.store(apart - 1, Ordering::Relaxed);
        }
        let task = self.handle(client, kind.name(), handled);
        running.spawn(async move {
            let _slot = slot;
            task.await;
        });
    }

    /// Runs the handlers for an event of the bot itself.
    async fn emitted(self: &Arc<Self>, client: &Client<S>, running: &mut JoinSet<()>, emitted: Emitted) {
        for handler in self.app_events.get(&emitted.kind).into_iter().flatten() {
            let (handler, event, to) = (handler.clone(), emitted.event.clone(), client.clone());
            let task = self.handle(client, emitted.name, async move { handler(to, event).await });
            self.spawn(running, task).await;
        }
    }

    /// Runs an event handler and reports its error.
    fn handle(
        self: &Arc<Self>,
        client: &Client<S>,
        name: &'static str,
        handler: impl Future<Output = Result> + Send + 'static,
    ) -> BoxFuture<'static, ()> {
        let (dispatch, client) = (self.clone(), client.clone());
        Box::pin(async move {
            let result = catch_panic(handler).await;
            dispatch.report(client, None, name, result).await;
        })
    }

    pub async fn report(&self, client: Client<S>, context: Option<BaseContext<S>>, name: &str, result: Result) {
        if let Err(error) = result {
            (self.on_error)(ErrorContext { client, context, name: name.to_owned() }, error).await;
        }
    }

    async fn all_middleware(&self, ctx: &BaseContext<S>) -> Result<Flow> {
        for middleware in &self.middleware {
            if middleware(ctx).await? == Flow::Stop {
                return Ok(Flow::Stop);
            }
        }
        Ok(Flow::Continue(()))
    }

    /// Whether nobody switched the command off here.
    pub async fn is_on(&self, ctx: &BaseContext<S>) -> Result<bool> {
        for switch in &self.switches {
            if !switch(ctx.clone()).await? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Makes the checks for slash commands that Discord does not make.
    async fn refuse(&self, ctx: &BaseContext<S>) -> Result<Option<Denied>> {
        if !self.is_on(ctx).await? {
            return Ok(Some(Denied::Disabled));
        }
        match ctx.command().and_then(|command| command.extra.as_deref()) {
            Some(rules) => prefix::refuse(ctx, rules).await,
            None => Ok(None),
        }
    }

    /// Runs the global middleware, then a command, component or modal.
    pub fn call<Fut: Future<Output = Result> + Send + 'static>(
        self: &Arc<Self>,
        ctx: BaseContext<S>,
        invoke: impl FnOnce(BaseContext<S>) -> Fut + Send + 'static,
    ) -> BoxFuture<'static, ()> {
        let dispatch = self.clone();
        Box::pin(async move {
            let started = Instant::now();
            let run = async {
                if dispatch.all_middleware(&ctx).await? == Flow::Stop { Ok(()) } else { invoke(ctx.clone()).await }
            };
            let run = catch_panic(run);
            tokio::pin!(run);
            let result = if dispatch.auto_defer && ctx.interaction().is_some() {
                tokio::select! {
                    biased;
                    result = &mut run => result,
                    () = sleep(SLOW) => tokio::join!(run, ctx.defer_late()).0,
                }
            } else {
                tokio::select! {
                    biased;
                    result = &mut run => result,
                    never = ctx.keep_typing() => match never {},
                }
            };
            cooldown::settle(&ctx).await;
            let ending = match (&result, ctx.0.progress.load(Ordering::Relaxed)) {
                (Err(_), _) => Ending::Failed,
                (_, done) if done == Ending::Ran as u8 => Ending::Ran,
                (_, done) if done == Ending::TimedOut as u8 => Ending::TimedOut,
                _ => Ending::Stopped,
            };
            if result.is_ok() && cfg!(debug_assertions) && ctx.is_left_open() {
                tracing::warn!(
                    handler = ctx.name(),
                    "ended without an answer, so the user sees that the bot did not respond"
                );
            }
            let unreachable = |error: &Error| matches!(error.downcast_ref(), Some(ResponseError::NoDirectMessages));
            if result.as_ref().is_err_and(unreachable) {
                let _ = ctx.tell(Denied::NoDirectMessages).await;
            } else {
                dispatch.report(ctx.client().clone(), Some(ctx.clone()), ctx.name(), result).await;
            }
            if ctx.interaction().is_none() {
                ctx.end_command(ending == Ending::Ran).await;
            }
            let finished = Finished { ending, duration: started.elapsed() };
            for hook in &dispatch.on_finish {
                hook(ctx.clone(), finished).await;
            }
        })
    }

    fn interaction(
        self: &Arc<Self>,
        client: &Client<S>,
        interaction: Arc<InteractionCreate>,
    ) -> Option<BoxFuture<'static, ()>> {
        interaction.user()?;
        let routes = &client.shared().routes;
        let context =
            |name: &str| BaseContext::new(client.clone(), Origin::Interaction(interaction.clone()), name.into());
        match &interaction.data {
            InteractionData::Command(data) => {
                let Some(route) = routes.commands.get(&(data.kind, data.name.as_str())) else {
                    if let Some(hook) = self.on_other.clone() {
                        return Some(self.call(context(&full_name(data)), async move |ctx| {
                            ctx.0.progress.store(Ending::Ran as u8, Ordering::Relaxed);
                            hook(ctx).await
                        }));
                    }
                    tracing::warn!(command = data.name, "Discord knows a command that this bot does not have");
                    return None;
                };
                let (dispatch, guard, invoke) = (self.clone(), route.guard, route.invoke);
                Some(self.call(context(&full_name(data)), async move |ctx| {
                    if let Some(denied) = dispatch.refuse(&ctx).await? {
                        return ctx.tell(denied).await;
                    }
                    if guard(&ctx).await? == Flow::Stop || prefix::read_lists(&ctx).await? == Flow::Stop {
                        return Ok(());
                    }
                    invoke(ctx).await
                }))
            }
            InteractionData::Autocomplete(data) => {
                let route = routes.commands.get(&(data.kind, data.name.as_str()))?;
                let (guard, suggest) = (route.guard, route.suggest);
                let (dispatch, ctx) = (self.clone(), context(&full_name(data)));
                Some(Box::pin(async move {
                    let result = async {
                        let allowed = !dispatch.check_autocomplete
                            || dispatch.all_middleware(&ctx).await? != Flow::Stop
                                && dispatch.refuse(&ctx).await?.is_none()
                                && guard(&ctx).await? != Flow::Stop;
                        let mut choices = if allowed { suggest(ctx.clone()).await? } else { Vec::new() };
                        choices.truncate(25);
                        ctx.defer_as(InteractionResponse::Autocomplete(choices), crate::reply::Phase::Replied).await
                    };
                    let result = catch_panic(result).await;
                    dispatch.report(ctx.client().clone(), None, ctx.name(), result).await;
                }))
            }
            InteractionData::Component(data) => self.by_custom_id(
                client,
                routes.components.find(signature::split(&data.custom_id).0),
                context,
                &data.custom_id,
            ),
            InteractionData::Modal(data) => self.by_custom_id(
                client,
                routes.modals.find(signature::split(&data.custom_id).0),
                context,
                &data.custom_id,
            ),
            _ => None,
        }
    }

    fn by_custom_id(
        self: &Arc<Self>,
        client: &Client<S>,
        route: Option<&super::routes::PatternRoute<S>>,
        context: impl Fn(&str) -> BaseContext<S>,
        custom_id: &str,
    ) -> Option<BoxFuture<'static, ()>> {
        let ctx = context(route.map_or(custom_id, |route| route.pattern));
        let user = ctx.user().id;
        if custom_id.starts_with(SHOW)
            && let Some((owner, answer)) = client.hidden().get(custom_id)
        {
            return Some(Box::pin(async move {
                let shown = if owner == user {
                    ctx.reply(answer.ephemeral()).await.map(drop)
                } else {
                    ctx.tell(Denied::NotYours).await
                };
                if let Err(error) = shown {
                    tracing::warn!(%error, "could not show a hidden answer");
                }
            }));
        }
        let refused = match client.shared().signer.check(custom_id, user) {
            Verdict::Fine => None,
            Verdict::Forged => Some(Denied::Expired),
            Verdict::NotYours => Some(Denied::NotYours),
        };
        if let Some(denied) = refused {
            tracing::debug!(%user, ?denied, "refused a custom ID with a signature");
            return Some(Box::pin(async move {
                let _ = ctx.tell(denied).await;
            }));
        }
        if client.shared().collectors.interactions.offer(&ctx) {
            return None;
        }
        let Some(route) = route else {
            tracing::debug!("nothing handles this custom ID");
            let expired = async move {
                // Not reaching the user is logged there.
                let _ = ctx.tell(Denied::Expired).await;
            };
            return self.answer_expired.then(|| Box::pin(expired) as BoxFuture<'static, ()>);
        };
        Some(self.call(ctx, route.invoke))
    }
}

/// The name of a command with its group and subcommand.
pub(super) fn full_name(data: &CommandData) -> String {
    let mut name = data.name.clone();
    let mut options = &data.options;
    while let Some(chosen) = options
        .iter()
        .find(|option| matches!(option.kind, CommandOptionType::SubCommand | CommandOptionType::SubCommandGroup))
    {
        name.push(' ');
        name.push_str(&chosen.name);
        options = &chosen.options;
    }
    name
}
