use std::panic::AssertUnwindSafe;
use std::sync::Arc;

use futures_util::FutureExt;
use tokio::sync::{Semaphore, mpsc};
use tokio::task::JoinSet;
use tokio::time::timeout;

use super::prefixes::UnknownHook;
use super::{Client, ErrorContext, GRACE, prefix};
use crate::cache::{Old, Projection};
use crate::context::{BaseContext, Origin};
use crate::cooldown;
use crate::denied::Denied;
use crate::gateway::{AnyEvent, Incoming};
use crate::handler::State;
use crate::middleware::Flow;
use crate::model::event::{Event, EventKind, InteractionCreate, MessageCreate};
use crate::model::*;
use crate::{BoxFuture, Error, Result};

/// A handler for one kind of event.
pub(super) type EventHandler<S> = Arc<dyn Fn(Client<S>, AnyEvent) -> BoxFuture<'static, Result> + Send + Sync>;
/// Reads what an event is about to change, and returns the handler with that in it.
pub(super) type OldHandler<S> = Box<dyn for<'a> Fn(&'a Client<S>, &'a Incoming) -> BoxFuture<'a, Ready> + Send + Sync>;
type Ready = Box<dyn FnOnce() -> BoxFuture<'static, Result> + Send>;
pub(super) type GlobalMiddleware<S> = for<'a> fn(&'a BaseContext<S>) -> BoxFuture<'a, Result<Flow>>;
pub(super) type Switch<S> = Box<dyn Fn(BaseContext<S>) -> BoxFuture<'static, Result<bool>> + Send + Sync>;
pub(super) type ErrorHook<S> = Box<dyn Fn(ErrorContext<S>, Error) -> BoxFuture<'static, ()> + Send + Sync>;

/// What to do with events. All shards share it.
pub(super) struct Dispatch<S> {
    /// Handlers by event, indexed by [`EventKind`].
    pub events: Vec<Vec<EventHandler<S>>>,
    /// The same for handlers that want to know what was there before.
    pub with_old: Vec<Vec<OldHandler<S>>>,
    pub middleware: Vec<GlobalMiddleware<S>>,
    /// What decides whether a command is on.
    pub switches: Vec<Switch<S>>,
    pub on_error: ErrorHook<S>,
    /// What to do with a prefix command that does not exist.
    pub on_unknown: Option<UnknownHook<S>>,
    /// Whether to answer clicks and forms that nothing handles.
    pub answer_expired: bool,
    /// Limits how many handlers run at once.
    pub slots: Arc<Semaphore>,
}

/// Turns a typed handler into one for any event.
pub(super) fn erase<S, E, F, Fut>(handler: F) -> EventHandler<S>
where
    E: Event,
    F: Fn(Client<S>, Arc<E>) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = Result> + Send + 'static,
{
    Arc::new(move |client, event| match event.downcast::<E>() {
        Ok(event) => Box::pin(handler(client, event)),
        Err(_) => Box::pin(async { Ok(()) }),
    })
}

/// The same for a handler that gets what the cache knew before.
pub(super) fn erase_with_old<S, E, P, F, Fut>(handler: F) -> OldHandler<S>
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
            let old = client.cache().old::<P>(incoming).await;
            let (client, event) = (client.clone(), incoming.event.clone().downcast::<E>());
            let ready: Ready = Box::new(move || match event {
                Ok(event) => Box::pin(handler(client, event, old)),
                Err(_) => Box::pin(async { Ok(()) }),
            });
            ready
        })
    })
}

/// Handles the events of one shard in order. Handlers run on their own, so a slow one blocks nothing.
pub(super) async fn run<S: State>(client: Client<S>, dispatch: Arc<Dispatch<S>>, mut events: mpsc::Receiver<Incoming>) {
    let mut running = JoinSet::new();
    while let Some(incoming) = events.recv().await {
        let mut with_old = Vec::new();
        for handler in dispatch.with_old.get(incoming.kind as usize).into_iter().flatten() {
            with_old.push(handler(&client, &incoming).await);
        }
        client.cache().update(&incoming).await;
        let Incoming { kind, event } = incoming;
        if kind == EventKind::InteractionCreate {
            if let Ok(interaction) = event.clone().downcast::<InteractionCreate>()
                && let Some(task) = dispatch.interaction(&client, interaction)
            {
                dispatch.spawn(&mut running, task).await;
            }
        } else if kind == EventKind::MessageCreate
            && let Ok(message) = event.clone().downcast::<MessageCreate>()
        {
            client.shared().collectors.messages.offer_all(&message);
            if let Some(task) = prefix::command(&client, &dispatch, message) {
                dispatch.spawn(&mut running, task).await;
            }
        }
        for handler in dispatch.events.get(kind as usize).into_iter().flatten() {
            let (for_handler, handler, event) = (client.clone(), handler.clone(), event.clone());
            let task = dispatch.handle(&client, kind, async move { handler(for_handler, event).await });
            dispatch.spawn(&mut running, task).await;
        }
        for handler in with_old {
            dispatch.spawn(&mut running, dispatch.handle(&client, kind, async move { handler().await })).await;
        }
        while running.try_join_next().is_some() {}
    }
    if timeout(GRACE, async { while running.join_next().await.is_some() {} }).await.is_err() {
        tracing::warn!(handlers = running.len(), "stopped handlers that did not finish in time");
    }
}

/// Turns a panic in a handler into an error, so the user still gets an answer.
pub(super) async fn catch_panic<T>(handler: impl Future<Output = Result<T>>) -> Result<T> {
    AssertUnwindSafe(handler).catch_unwind().await.unwrap_or_else(|panic| {
        let text = panic.downcast_ref::<&str>().copied().or_else(|| panic.downcast_ref::<String>().map(String::as_str));
        Err(format!("the handler panicked: {}", text.unwrap_or("no message")).into())
    })
}

impl<S: State> Dispatch<S> {
    async fn spawn(&self, running: &mut JoinSet<()>, task: BoxFuture<'static, ()>) {
        let slot = match self.slots.clone().try_acquire_owned() {
            Ok(slot) => Ok(slot),
            Err(_) => {
                tracing::warn!("the most handlers allowed are running, new events wait");
                self.slots.clone().acquire_owned().await
            }
        };
        running.spawn(async move {
            let _slot = slot;
            task.await;
        });
    }

    /// Runs an event handler and reports its error.
    fn handle(
        self: &Arc<Self>,
        client: &Client<S>,
        kind: EventKind,
        handler: impl Future<Output = Result> + Send + 'static,
    ) -> BoxFuture<'static, ()> {
        let (dispatch, client) = (self.clone(), client.clone());
        Box::pin(async move {
            let result = catch_panic(handler).await;
            dispatch.report(client, None, kind.name(), result).await;
        })
    }

    pub async fn report(&self, client: Client<S>, context: Option<BaseContext<S>>, name: &str, result: Result) {
        if let Err(error) = result {
            (self.on_error)(ErrorContext { client, context, name: name.to_owned() }, error).await;
        }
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

    /// Runs the global middleware, then a command, component or modal.
    pub fn call<Fut: Future<Output = Result> + Send + 'static>(
        self: &Arc<Self>,
        ctx: BaseContext<S>,
        invoke: impl FnOnce(BaseContext<S>) -> Fut + Send + 'static,
    ) -> BoxFuture<'static, ()> {
        let dispatch = self.clone();
        Box::pin(async move {
            let run = async {
                for middleware in &dispatch.middleware {
                    if middleware(&ctx).await? == Flow::Stop {
                        return Ok(());
                    }
                }
                invoke(ctx.clone()).await
            };
            let result = catch_panic(run).await;
            cooldown::settle(&ctx).await;
            dispatch.report(ctx.client().clone(), Some(ctx.clone()), ctx.name(), result).await;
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
                    tracing::warn!(command = data.name, "Discord knows a command that this bot does not have");
                    return None;
                };
                let (dispatch, guard, invoke) = (self.clone(), route.guard, route.invoke);
                Some(self.call(context(&full_name(data)), async move |ctx| {
                    if !dispatch.is_on(&ctx).await? {
                        return ctx.tell(Denied::Disabled).await;
                    }
                    if guard(&ctx).await? == Flow::Stop { Ok(()) } else { invoke(ctx).await }
                }))
            }
            InteractionData::Autocomplete(data) => {
                let suggest = routes.commands.get(&(data.kind, data.name.as_str()))?.suggest;
                let (dispatch, ctx) = (self.clone(), context(&full_name(data)));
                Some(Box::pin(async move {
                    let result = async {
                        let mut choices = suggest(ctx.clone()).await?;
                        choices.truncate(25);
                        ctx.defer_as(InteractionResponse::Autocomplete(choices), crate::reply::Phase::Replied).await
                    };
                    let result = catch_panic(result).await;
                    dispatch.report(ctx.client().clone(), None, ctx.name(), result).await;
                }))
            }
            InteractionData::Component(data) => {
                self.by_custom_id(client, routes.components.find(&data.custom_id), context, &data.custom_id)
            }
            InteractionData::Modal(data) => {
                self.by_custom_id(client, routes.modals.find(&data.custom_id), context, &data.custom_id)
            }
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
