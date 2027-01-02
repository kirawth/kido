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
use tracing::{Instrument, Span};

use super::answers::SHOW;
use super::prefixes::UnknownHook;
use super::webhook::Click;
use super::{Client, ErrorContext, GRACE, Task, prefix};
use crate::app_event::{Emitted, GuildWatch};
use crate::cache::{Caches, Old, Projection};
use crate::cluster::Window;
use crate::context::{AGAIN, BaseContext, Origin, ResponseError};
use crate::cooldown;
use crate::denied::Denied;
use crate::endpoint;
use crate::gateway::{AnyEvent, Incoming, Queue};
use crate::handler::State;
use crate::middleware::Flow;
use crate::model::event::{Event, EventKind, GuildAuditLogEntryCreate, InteractionCreate, MessageCreate};
use crate::model::*;
use crate::monitor::{self, ErrorCode};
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

pub(super) type ErrorObserver<S> = Box<dyn Fn(&ErrorContext<S>, &Error) + Send + Sync>;

pub(super) type FinishHook<S> = Box<dyn Fn(BaseContext<S>, Finished) -> BoxFuture<'static, ()> + Send + Sync>;

pub(super) type OtherHook<S> = Arc<dyn Fn(BaseContext<S>) -> BoxFuture<'static, Result> + Send + Sync>;

/// Discord waits 3 seconds for the first answer. The rest is for the way there.
const SLOW: Duration = Duration::from_secs(2);
/// How long the other processes have to say that they wait for a click.
const PASSING: Duration = Duration::from_millis(1500);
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
    /// How much of that it waited for users in a collector.
    pub waited: Duration,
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

/// What the log says about everything in an event handler.
fn span(name: &'static str, shard: Option<u32>) -> Span {
    tracing::info_span!(parent: None, "event", name, shard)
}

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
    pub error_observers: Vec<ErrorObserver<S>>,
    /// From when on the log warns about a handler.
    pub slow_after: Option<Duration>,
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

/// Handles the events of new shards when their number changes.
pub(super) async fn run_sets<S: State>(
    client: Client<S>,
    dispatch: Arc<Dispatch<S>>,
    mut sets: mpsc::UnboundedReceiver<Vec<Queue>>,
) {
    let mut running = JoinSet::new();
    loop {
        let queues = tokio::select! {
            queues = sets.recv() => queues,
            Some(_) = running.join_next() => continue,
        };
        let Some(queues) = queues else { break };
        // They have waited for their guilds already.
        client.all_loaded(queues.len() as u32);
        for queue in queues {
            running.spawn(run(client.clone(), dispatch.clone(), queue));
        }
    }
    while running.join_next().await.is_some() {}
}

/// Handles the events of one shard in order. Handlers run on their own, so a slow one blocks nothing.
pub(super) async fn run<S: State>(
    client: Client<S>,
    dispatch: Arc<Dispatch<S>>,
    Queue { shard, first, mut events, down, end }: Queue,
) {
    let mut running = JoinSet::new();
    let (mut guilds, mut loaded_by) = (GuildWatch::with_down(down), None);
    let mut first = first.into_iter();
    loop {
        let incoming = match loaded_by.filter(|_| guilds.is_loading()) {
            _ if first.len() > 0 => first.next(),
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
                && let Some(mut task) = dispatch.interaction(&client, interaction.clone())
            {
                if client.shared().over_http.is_shared(interaction.id) {
                    let client = client.clone();
                    task = Box::pin(async move {
                        if client.is_first(interaction.id).await {
                            task.await;
                        }
                    });
                }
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
            dispatch.listen(&client, &mut running, handler, shard, kind, &event).await;
        }
        for handler in with_old {
            let task = dispatch.handle(&client, span(kind.name(), shard), kind.name(), async move { handler().await });
            dispatch.spawn(&mut running, task).await;
        }
        while running.try_join_next().is_some() {}
    }
    drop(end);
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
                    let span = tracing::info_span!("task", name);
                    let work = async move {
                        let result = catch_panic(work).await;
                        dispatch.report(client, None, &name, result).await;
                    };
                    running.spawn(work.instrument(span));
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
        shard: Option<u32>,
        kind: EventKind,
        event: &AnyEvent,
    ) {
        // Taken before the handler starts. One that holds something others wait for must not wait for them.
        let slot = self.slot().await;
        let mut handled = (listener.run)(client.clone(), event.clone());
        let span = span(kind.name(), shard);
        let apart = listener.apart.load(Ordering::Relaxed);
        if apart == 0 {
            let started = Instant::now();
            let finished = span.in_scope(|| catch_panic(&mut handled).now_or_never());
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
        let task = self.handle(client, span, kind.name(), handled);
        running.spawn(async move {
            let _slot = slot;
            task.await;
        });
    }

    /// Runs the handlers for an event of the bot itself.
    async fn emitted(self: &Arc<Self>, client: &Client<S>, running: &mut JoinSet<()>, emitted: Emitted) {
        for handler in self.app_events.get(&emitted.kind).into_iter().flatten() {
            let (handler, event, to) = (handler.clone(), emitted.event.clone(), client.clone());
            let span = tracing::info_span!(parent: None, "event", name = emitted.name);
            let task = self.handle(client, span, emitted.name, async move { handler(to, event).await });
            self.spawn(running, task).await;
        }
    }

    /// Runs an event handler and reports its error.
    fn handle(
        self: &Arc<Self>,
        client: &Client<S>,
        span: Span,
        name: &'static str,
        handler: impl Future<Output = Result> + Send + 'static,
    ) -> BoxFuture<'static, ()> {
        let (dispatch, client) = (self.clone(), client.clone());
        let handled = async move {
            let result = catch_panic(handler).await;
            dispatch.report(client, None, name, result).await;
        };
        Box::pin(handled.instrument(span))
    }

    pub async fn report(&self, client: Client<S>, context: Option<BaseContext<S>>, name: &str, result: Result) {
        if let Err(error) = result {
            let context = ErrorContext { client, context, name: name.to_owned(), code: ErrorCode::random() };
            for observe in &self.error_observers {
                observe(&context, &error);
            }
            (self.on_error)(context, error).await;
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
        let (guild, shards) = (ctx.guild_id(), ctx.client().shards());
        let span = tracing::info_span!(
            parent: None,
            "handler",
            name = ctx.name(),
            user = %ctx.user().id,
            guild = guild.map(display),
            shard = (!shards.is_empty()).then(|| guild.map_or(0, |guild| shards.of_guild(guild))),
        );
        let handled = async move {
            let started = Instant::now();
            let run = async {
                if dispatch.all_middleware(&ctx).await? == Flow::Stop { Ok(()) } else { invoke(ctx.clone()).await }
            };
            let run = monitor::measure(catch_panic(run));
            tokio::pin!(run);
            let (result, measured) = if dispatch.auto_defer && ctx.interaction().is_some() {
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
            let finished = Finished { ending, duration: started.elapsed(), waited: measured.waited };
            let busy = finished.duration.saturating_sub(finished.waited);
            if dispatch.slow_after.is_some_and(|most| busy > most) {
                tracing::warn!("took {:.1} s: {measured}", busy.as_secs_f64());
            }
            for hook in &dispatch.on_finish {
                hook(ctx.clone(), finished).await;
            }
        };
        Box::pin(handled.instrument(span))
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
        if let Some(show) = client.show_hidden(&ctx) {
            return Some(show);
        }
        if let Some(key) = custom_id.strip_prefix(AGAIN).map(str::to_owned) {
            return Some(Box::pin(async move {
                if let Err(error) = ctx.open_kept(&key).await {
                    tracing::warn!(%error, "could not open a form again");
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
            let (client, answer_expired) = (client.clone(), self.answer_expired);
            let body = ctx.interaction().and_then(|click| client.shared().over_http.take_click(click.id));
            if let Some(body) = body {
                return Some(Box::pin(async move {
                    if !client.pass_click(body).await && answer_expired {
                        let _ = ctx.tell(Denied::Expired).await;
                    }
                }));
            }
            let expired = async move {
                // Not reaching the user is logged there.
                let _ = ctx.tell(Denied::Expired).await;
            };
            return self.answer_expired.then(|| Box::pin(expired) as BoxFuture<'static, ()>);
        };
        Some(self.call(ctx, route.invoke))
    }
}

fn custom_id(data: &InteractionData) -> Option<&str> {
    match data {
        InteractionData::Component(data) => Some(&data.custom_id),
        InteractionData::Modal(data) => Some(&data.custom_id),
        _ => None,
    }
}

impl<S: State> Client<S> {
    /// Whether no other process has had this request. It is recorded and sent again otherwise.
    async fn is_first(&self, id: InteractionId) -> bool {
        let Some(peers) = self.peers().filter(|_| self.shared().over_http.is_shared(id)) else { return true };
        let once = Window::new(format!("interaction:{id}"), 1, 2 * endpoint::MAX_AGE);
        // Without the hub, the bot goes on.
        let is_first = peers.hub().take(vec![once]).await.map_or(true, |wait| wait.is_zero());
        if !is_first {
            tracing::warn!("refused an interaction that another process has had");
        }
        is_first
    }

    /// Shows the rest of an answer if this is the button for it.
    fn show_hidden(&self, ctx: &BaseContext<S>) -> Option<BoxFuture<'static, ()>> {
        let (owner, answer) =
            self.hidden().get(custom_id(&ctx.interaction()?.data).filter(|id| id.starts_with(SHOW))?)?;
        let ctx = ctx.clone();
        Some(Box::pin(async move {
            let shown = if owner == ctx.user().id {
                ctx.reply(answer.ephemeral()).await.map(drop)
            } else {
                ctx.tell(Denied::NotYours).await
            };
            if let Err(error) = shown {
                tracing::warn!(%error, "could not show a hidden answer");
            }
        }))
    }

    /// Hands a click that came over HTTP to the process that waits for it. Returns whether one did.
    async fn pass_click(&self, body: String) -> bool {
        let Some(peers) = self.peers() else { return false };
        match peers.ask(&Click(body), PASSING).await {
            Ok(answers) => answers.iter().any(|(_, answer)| matches!(answer, Ok(true))),
            Err(error) => {
                tracing::warn!(%error, "could not ask the other processes about a click");
                false
            }
        }
    }

    /// Takes a click from another process, which has checked it, if something here waits for it.
    pub(super) async fn take_click(&self, body: &str) -> Result<bool> {
        let click = Arc::new(InteractionCreate(parse(body)?));
        let Some(custom_id) = custom_id(&click.data) else { return Ok(false) };
        let ctx = BaseContext::new(self.clone(), Origin::Interaction(click.clone()), custom_id.into());
        if let Some(show) = self.show_hidden(&ctx) {
            show.await;
            return Ok(true);
        }
        Ok(self.shared().collectors.interactions.offer(&ctx))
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
