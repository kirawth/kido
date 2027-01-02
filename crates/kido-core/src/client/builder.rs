use std::any::TypeId;
use std::collections::HashMap;
use std::fmt;
use std::hash::Hash;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};
use std::time::Duration;

use serde::de::DeserializeOwned;
use tokio::sync::{Semaphore, mpsc, watch};
use tokio::task::JoinSet;

use super::audit::Audited;
use super::dispatch::{
    self, Dispatch, ErrorHook, ErrorObserver, EventHandler, FinishHook, Finished, GlobalMiddleware, Listener,
    OldHandler, OtherHook, Switch,
};
use super::peers::{Answerer, Questions};
use super::prefixes::{PrefixRules, Prefixes, UnknownCommand, UnknownHook};
use super::register::Target;
use super::routes::Routes;
use super::webhook::{Click, Intake, Requests};
use super::{
    Client, ClientError, DeniedHook, ErrorContext, Extensions, Hook, LanguageHook, MiddlewareObserver, PrivateAnswers,
    Running, SHARED, Shared, register, streams,
};
use crate::app_event::AppEvent;
use crate::cache::{Caches, Caching, Old, Projection};
use crate::clock::Clock;
use crate::cluster::{Cluster, Peers, Question, Seal};
use crate::collector::Collectors;
use crate::command::{Complete, Typing};
use crate::component::Component;
use crate::context::BaseContext;
use crate::cooldown::{AnyCooldowns, CooldownStore, InMemoryCooldowns};
use crate::denied::Denied;
use crate::gateway::{self, EVENT_QUEUE, RawEvent, Shards, Started, Wanted};
use crate::handler::{Run, State};
use crate::http::{Http, HttpBuilder, RequestInfo};
use crate::jobs::{Job, JobKind};
use crate::middleware::{Flow, Middleware, MiddlewareInfo};
use crate::modal::Modal;
use crate::model::body::AllowedMentions;
use crate::model::component::{ActionRow, Button};
use crate::model::event::{
    Event, EventKind, GuildAuditLogEntryCreate, InteractionCreate, MessageCreate, MessageDelete, MessageDeleteBulk,
    MessageUpdate,
};
use crate::model::presence::UpdatePresence;
use crate::model::*;
use crate::monitor::with_causes;
use crate::plugin::Plugin;
use crate::schedule::{self, Every, EveryKind, Kind, Recurring, Task, TaskKind};
use crate::screen::{self, Screen};
use crate::settings;
use crate::signature::Signer;
use crate::stash::{AnyStash, InMemoryStash, StashStore};
use crate::storage::{AnyStorage, InMemoryStorage, Storage};
use crate::style::Style;
use crate::{BoxFuture, Error, Result};

/// Handlers that may run at the same time by default.
const MAX_HANDLERS: usize = 4096;
/// From when on the log warns about a handler. Discord gives up on an interaction after this time.
const SLOW_AFTER: Duration = Duration::from_secs(3);

type OldCheck = fn(&Caches) -> Result<(), String>;
type RequestObserver = Box<dyn Fn(&RequestInfo<'_>) + Send + Sync>;
type HttpSettings = Box<dyn FnOnce(HttpBuilder) -> HttpBuilder + Send>;

/// Describes a bot. Made by [`Client::builder`].
#[must_use = "a bot does nothing until `run` or `start`"]
pub struct ClientBuilder<S> {
    token: String,
    api_url: Option<String>,
    http: Option<HttpSettings>,
    mentions: AllowedMentions,
    state: S,
    routes: Routes<S>,
    events: Vec<Vec<EventHandler<S>>>,
    with_old: Vec<Vec<OldHandler<S>>>,
    app_events: HashMap<TypeId, Vec<EventHandler<S>>>,
    /// Checks of these handlers that need to know everything that is kept.
    old_checks: Vec<OldCheck>,
    middleware: Vec<GlobalMiddleware<S>>,
    switches: Vec<Switch<S>>,
    answer_expired: Option<bool>,
    auto_defer: bool,
    check_autocomplete: bool,
    on_finish: Vec<FinishHook<S>>,
    on_error: Option<ErrorHook<S>>,
    error_observers: Vec<ErrorObserver<S>>,
    slow_after: Option<Duration>,
    on_denied: Option<DeniedHook<S>>,
    language: Option<LanguageHook<S>>,
    style: Option<Style>,
    premium_unlocked: bool,
    prefixes: PrefixRules<S>,
    on_unknown: Option<UnknownHook<S>>,
    wanted: Wanted,
    caches: Caches,
    cooldowns: Box<dyn AnyCooldowns>,
    stash: Box<dyn AnyStash>,
    storage: Box<dyn AnyStorage>,
    clock: Clock,
    kinds: Vec<Arc<dyn Kind<S>>>,
    every: Vec<Recurring<S>>,
    signing_key: Option<Vec<u8>>,
    extensions: Extensions,
    intents: Intents,
    presence: Option<UpdatePresence>,
    gateway: bool,
    cluster: Option<Cluster>,
    questions: Questions<S>,
    shards: Option<u32>,
    keep_sessions: Option<PathBuf>,
    auto_reshard: bool,
    max_handlers: usize,
    target: Target,
    on_other: Option<OtherHook<S>>,
    register: bool,
    request_observers: Vec<RequestObserver>,
    middleware_observers: Vec<MiddlewareObserver>,
    start_hooks: Vec<Hook<S>>,
    stop_hooks: Vec<Hook<S>>,
    problems: Vec<String>,
}

// The token stays out of this.
impl<S> fmt::Debug for ClientBuilder<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ClientBuilder").field("intents", &self.intents).finish_non_exhaustive()
    }
}

impl ClientBuilder<()> {
    pub(super) fn new(token: String) -> Self {
        Self::with_state(token, ())
    }

    /// Sets the data that handlers share, such as a database pool. Call it before adding handlers.
    pub fn state<S: State>(self, state: S) -> ClientBuilder<S> {
        // All fields by name, so that a new one cannot be forgotten.
        let Self {
            token,
            api_url,
            http,
            mentions,
            state: _,
            routes,
            events,
            with_old,
            app_events,
            old_checks,
            middleware,
            switches,
            answer_expired,
            auto_defer,
            check_autocomplete,
            on_finish,
            on_error,
            error_observers,
            slow_after,
            on_denied,
            language,
            style,
            premium_unlocked,
            prefixes,
            on_unknown,
            wanted,
            caches,
            cooldowns,
            stash,
            storage,
            clock,
            kinds,
            every,
            signing_key,
            extensions,
            intents,
            presence,
            gateway,
            cluster,
            questions,
            shards,
            keep_sessions,
            auto_reshard,
            max_handlers,
            target,
            on_other,
            register,
            request_observers,
            middleware_observers,
            start_hooks,
            stop_hooks,
            mut problems,
        } = self;
        if !routes.is_empty()
            || !events.is_empty()
            || !with_old.is_empty()
            || !app_events.is_empty()
            || !middleware.is_empty()
            || !switches.is_empty()
            || !on_finish.is_empty()
            || on_error.is_some()
            || !error_observers.is_empty()
            || on_denied.is_some()
            || language.is_some()
            || on_unknown.is_some()
            || !kinds.is_empty()
            || !every.is_empty()
            || !questions.is_empty()
            || on_other.is_some()
            || !start_hooks.is_empty()
            || !stop_hooks.is_empty()
            || prefixes.ask.is_some()
            || prefixes.optional.is_some()
        {
            problems.push("`state` has to be called before handlers, hooks and plugins are added".into());
        }
        ClientBuilder {
            prefixes: prefixes.for_state(),
            problems,
            wanted,
            old_checks,
            api_url,
            http,
            mentions,
            answer_expired,
            auto_defer,
            check_autocomplete,
            slow_after,
            style,
            premium_unlocked,
            caches,
            cooldowns,
            stash,
            storage,
            clock,
            signing_key,
            extensions,
            intents,
            presence,
            gateway,
            cluster,
            shards,
            keep_sessions,
            auto_reshard,
            max_handlers,
            target,
            register,
            request_observers,
            middleware_observers,
            ..ClientBuilder::with_state(token, state)
        }
    }
}

impl<S: State> ClientBuilder<S> {
    fn with_state(token: String, state: S) -> Self {
        Self {
            token,
            api_url: None,
            http: None,
            mentions: AllowedMentions::direct(),
            state,
            routes: Routes::default(),
            events: Vec::new(),
            with_old: Vec::new(),
            app_events: HashMap::new(),
            old_checks: Vec::new(),
            middleware: Vec::new(),
            switches: Vec::new(),
            answer_expired: None,
            auto_defer: true,
            check_autocomplete: true,
            on_finish: Vec::new(),
            on_error: None,
            error_observers: Vec::new(),
            slow_after: Some(SLOW_AFTER),
            on_denied: None,
            language: None,
            style: None,
            premium_unlocked: false,
            prefixes: PrefixRules::default(),
            on_unknown: None,
            wanted: Wanted::default(),
            caches: Caches::default(),
            cooldowns: Box::new(InMemoryCooldowns::default()),
            stash: Box::new(InMemoryStash::default()),
            storage: Box::new(InMemoryStorage::default()),
            clock: Clock::system(),
            kinds: Vec::new(),
            every: Vec::new(),
            signing_key: None,
            extensions: Extensions::new(),
            intents: Intents::empty(),
            presence: None,
            gateway: true,
            cluster: None,
            questions: Questions::new(),
            shards: None,
            keep_sessions: None,
            auto_reshard: false,
            max_handlers: MAX_HANDLERS,
            target: Target::default(),
            on_other: None,
            register: true,
            request_observers: Vec::new(),
            middleware_observers: Vec::new(),
            start_hooks: Vec::new(),
            stop_hooks: Vec::new(),
            problems: Vec::new(),
        }
    }

    fn check(&mut self, result: Result<(), String>) {
        self.problems.extend(result.err());
    }

    /// Adds a command. It is registered with Discord when the bot starts.
    pub fn command<C>(mut self) -> Self
    where
        C: Run<S> + Complete<S>,
        C::Middleware: Middleware<S>,
    {
        let result = self.routes.add_command::<C>(None);
        self.check(result);
        self
    }

    /// Adds a command that only exists in one guild.
    pub fn guild_command<C>(mut self, guild: impl Into<GuildId>) -> Self
    where
        C: Run<S> + Complete<S>,
        C::Middleware: Middleware<S>,
    {
        let result = self.routes.add_command::<C>(Some(guild.into()));
        self.check(result);
        self
    }

    /// Adds the handler for a button or select menu.
    pub fn component<C>(mut self) -> Self
    where
        C: Component + Run<S>,
        C::Middleware: Middleware<S>,
    {
        let result = self.routes.add_component::<C>();
        self.check(result);
        self
    }

    /// Adds a [`Screen`], a message that shows a value and changes with it.
    pub fn screen<T: Screen<S>>(mut self) -> Self {
        let result = self.routes.add_screen::<T>();
        self.check(result);
        self.on_start(|client: Client<S>| async move {
            client.spawn(format!("old screens of {}", T::NAME), screen::sweep(client.clone(), T::NAME));
            Ok(())
        })
    }

    /// Adds the handler for a modal.
    pub fn modal<M>(mut self) -> Self
    where
        M: Modal + Run<S>,
        M::Middleware: Middleware<S>,
    {
        let result = self.routes.add_modal::<M>();
        self.check(result);
        self
    }

    /// Adds a handler for an event. The intents it needs are requested on their own.
    ///
    /// A handler gets a task of its own when it starts to wait, so a slow one holds up neither the others nor the
    /// next events. Work that keeps the processor busy for long belongs in [`tokio::task::spawn_blocking`].
    pub fn event<E, F, Fut>(self, handler: F) -> Self
    where
        E: Event,
        F: Fn(Client<S>, Arc<E>) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result> + Send + 'static,
    {
        self.add_event::<E>(dispatch::erase(handler))
    }

    /// Adds a handler that also gets what the [`cache`](Self::cache) knew before the event, such as the text
    /// of a message before it was edited or deleted.
    ///
    /// `P` is anything the cache keeps and the event changes, such as [`Message`] for
    /// [`MessageUpdate`](crate::model::event::MessageUpdate). Handlers that do not need the old value should use
    /// [`event`](Self::event), which does not read the cache.
    pub fn event_with_old<E, P, F, Fut>(self, handler: F) -> Self
    where
        E: Event,
        P: Projection,
        F: Fn(Client<S>, Arc<E>, Old<P>) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result> + Send + 'static,
    {
        self.add_with_old(|cache, incoming| Box::pin(async move { Some(cache.old(incoming).await) }), handler)
    }

    /// Like [`event_with_old`](Self::event_with_old), but only for events that change something in `P`.
    ///
    /// Discord sends an update of a member also if only their avatar is new, and a presence once for each server
    /// that they share with the bot. With a [`Projection`] of the fields that the handler uses, it sleeps through
    /// the rest. Something that the cache did not know counts as changed, and `old` is then empty.
    pub fn event_if_changed<E, P, F, Fut>(self, handler: F) -> Self
    where
        E: Event,
        P: Projection + PartialEq,
        F: Fn(Client<S>, Arc<E>, Old<P>) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result> + Send + 'static,
    {
        self.add_with_old(|cache, incoming| Box::pin(cache.old_if_changed(incoming)), handler)
    }

    fn add_with_old<E, P, F, Fut>(mut self, read: dispatch::ReadOld<P>, handler: F) -> Self
    where
        E: Event,
        P: Projection,
        F: Fn(Client<S>, Arc<E>, Old<P>) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result> + Send + 'static,
    {
        at_kind(&mut self.with_old, E::KIND).push(dispatch::erase_with_old(read, handler));
        self.old_checks.push(|caches| caches.check_old::<P>(E::KIND));
        self.wanted.add::<E>();
        self.intents |= E::INTENTS;
        self
    }

    /// Adds a handler that gets events with the same key one after the other, in the order they came. Other
    /// handlers run at the same time, so somebody may leave before the handler for their joining is done.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use kido_core::{Result, client::Client, model::event::VoiceStateUpdate};
    /// # async fn log(_: Client, _: Arc<VoiceStateUpdate>) -> Result { Ok(()) }
    /// let bot = Client::builder("token").event_ordered(|state: &VoiceStateUpdate| state.guild_id, log);
    /// ```
    pub fn event_ordered<E, K, F, Fut>(self, key: impl Fn(&E) -> K + Send + Sync + 'static, handler: F) -> Self
    where
        E: Event,
        K: Eq + Hash + Clone + Send + 'static,
        F: Fn(Client<S>, Arc<E>) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result> + Send + 'static,
    {
        self.add_event::<E>(streams::ordered(key, handler))
    }

    /// Adds a handler that gets events with the same key as one list: the first one, and all that come within
    /// `time` after it. This is for things that come in crowds, such as 50 people who join within a second.
    pub fn event_grouped<E, K, F, Fut>(
        self,
        time: Duration,
        key: impl Fn(&E) -> K + Send + Sync + 'static,
        handler: F,
    ) -> Self
    where
        E: Event,
        K: Eq + Hash + Clone + Send + 'static,
        F: Fn(Client<S>, K, Vec<Arc<E>>) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result> + Send + 'static,
    {
        self.add_event::<E>(streams::grouped(time, key, handler))
    }

    /// Adds a handler that also gets the entry of the audit log: who did it and why, in
    /// [`AuditLogEntry::user_id`] and [`AuditLogEntry::reason`].
    ///
    /// It waits up to three seconds for the entry. `None` means that there is none, for example because somebody
    /// left without being kicked or deleted their own message, or that the bot may not view the audit log.
    pub fn event_with_actor<E, F, Fut>(mut self, handler: F) -> Self
    where
        E: Audited,
        F: Fn(Client<S>, Arc<E>, Option<AuditLogEntry>) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result> + Send + 'static,
    {
        self.wanted.add::<GuildAuditLogEntryCreate>();
        self.intents |= GuildAuditLogEntryCreate::INTENTS;
        let handler = Arc::new(handler);
        self.event(move |client: Client<S>, event: Arc<E>| {
            let handler = handler.clone();
            async move {
                let entry = match event.sought() {
                    Some(sought) => client.actor_of(sought).await,
                    None => None,
                };
                handler(client, event, entry).await
            }
        })
    }

    /// Adds a handler for an event of your own, or for one that Kido makes, such as
    /// [`GuildJoined`](crate::app_event::GuildJoined).
    pub fn app_event<E, F, Fut>(mut self, handler: F) -> Self
    where
        E: AppEvent,
        F: Fn(Client<S>, Arc<E>) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result> + Send + 'static,
    {
        let (intents, events) = E::needs();
        self.intents |= intents;
        events.into_iter().for_each(|event| self.wanted.add_decoder(event));
        let erased: EventHandler<S> = Arc::new(move |client, event| match event.downcast::<E>() {
            Ok(event) => Box::pin(handler(client, event)),
            Err(_) => Box::pin(async { Ok(()) }),
        });
        self.app_events.entry(TypeId::of::<E>()).or_default().push(erased);
        self
    }

    /// Like [`app_event`](Self::app_event), for an event that may also come from another process of the
    /// [`cluster`](crate::cluster), from [`Client::emit_everywhere`].
    pub fn shared_event<E, F, Fut>(mut self, handler: F) -> Self
    where
        E: AppEvent + DeserializeOwned,
        F: Fn(Client<S>, Arc<E>) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result> + Send + 'static,
    {
        let receive: Answerer<S> = Arc::new(|client, data| {
            Box::pin(async move {
                client.emit(serde_json::from_value::<E>(data)?);
                Ok(serde_json::Value::Null)
            })
        });
        // Several handlers for the same event share this.
        self.questions.entry(format!("{SHARED}{}", E::NAME)).or_insert(receive);
        self.app_event(handler)
    }

    fn add_event<E: Event>(mut self, handler: EventHandler<S>) -> Self {
        at_kind(&mut self.events, E::KIND).push(handler);
        self.wanted.add::<E>();
        self.intents |= E::INTENTS;
        self
    }

    /// Runs a middleware before every command, component and modal. Its output is not kept.
    pub fn middleware<M: Middleware<S>>(mut self) -> Self {
        fn call<S: State, M: Middleware<S>>(ctx: &BaseContext<S>) -> BoxFuture<'_, Result<Flow>> {
            Box::pin(async move {
                Ok(match M::observed(ctx).await? {
                    Flow::Continue(_) => Flow::Continue(()),
                    Flow::Stop => Flow::Stop,
                })
            })
        }
        self.middleware.push(call::<S, M>);
        self
    }

    /// Decides for each use of a command whether it is on. If not, the user is told that it is switched off
    /// here. [`BaseContext::command`] says which one it is. With several of these, all have to agree.
    ///
    /// [`Switches`](crate::switches::Switches) does this for you and remembers what is off.
    pub fn command_switch<F, Fut>(mut self, is_on: F) -> Self
    where
        F: Fn(BaseContext<S>) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<bool>> + Send + 'static,
    {
        self.switches.push(Box::new(move |ctx| Box::pin(is_on(ctx))));
        self
    }

    /// Whether to tell users that a button, menu or form has expired if nothing handles it, such as after a
    /// collector has ended. Otherwise, Discord says that the interaction failed.
    ///
    /// This is on, unless the bot has an [`event`](Self::event) handler for [`InteractionCreate`]. Switch it off
    /// if something else answers them, such as a collector in another process behind a
    /// [`webhook endpoint`](crate::endpoint).
    pub fn answer_expired(mut self, answer: bool) -> Self {
        self.answer_expired = Some(answer);
        self
    }

    /// Whether to show "thinking" when a command has not answered after 2 seconds, because Discord gives up
    /// after 3. This is on. The answer may then come up to 15 minutes later.
    ///
    /// Forms and Activities can only be the first answer, so open them before that. A command that may take
    /// longer to open one can say `#[command(defer = "never")]`. Clicks that a collector takes are not watched.
    pub fn auto_defer(mut self, defer: bool) -> Self {
        self.auto_defer = defer;
        self
    }

    /// Whether middleware also runs before the suggestions for an option, which is the default. Without it,
    /// anybody who sees a command gets its suggestions.
    pub fn check_autocomplete(mut self, check: bool) -> Self {
        self.check_autocomplete = check;
        self
    }

    /// Runs after every command, component and modal, such as to count them or to log slow ones. It knows
    /// how they ended. Errors go to [`on_error`](Self::on_error) first.
    pub fn on_finish<F, Fut>(mut self, hook: F) -> Self
    where
        F: Fn(BaseContext<S>, Finished) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = ()> + Send + 'static,
    {
        self.on_finish.push(Box::new(move |ctx, finished| Box::pin(hook(ctx, finished))));
        self
    }

    /// The log warns about commands, components and modals that take longer than this, and says what took the time:
    /// checks, requests, rate limits, and what you measure with [`timed`](crate::monitor::timed). Waiting for users
    /// in a collector does not count. 3 seconds by default, `None` for never.
    pub fn slow_after(mut self, time: impl Into<Option<Duration>>) -> Self {
        self.slow_after = time.into();
        self
    }

    /// Gives the bot a [look](crate::style): its color, and cards for success, warnings and errors. What Kido says itself
    /// is a card too then.
    pub fn style(mut self, style: Style) -> Self {
        self.style = Some(style);
        self
    }

    /// Replaces what happens when a handler returns an error or panics.
    ///
    /// Without it, the error is logged and the user is told that something went wrong.
    pub fn on_error<F, Fut>(mut self, hook: F) -> Self
    where
        F: Fn(ErrorContext<S>, Error) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = ()> + Send + 'static,
    {
        self.on_error = Some(Box::new(move |ctx, error| Box::pin(hook(ctx, error))));
        self
    }

    /// Replaces how users are told that something did not run: a missing permission, a cooldown, a wrong
    /// argument and the others in [`Denied`].
    ///
    /// Without it, they get a short English text that only they can see.
    pub fn on_denied<F, Fut>(mut self, hook: F) -> Self
    where
        F: Fn(BaseContext<S>, Denied) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result> + Send + 'static,
    {
        self.on_denied = Some(Box::new(move |ctx, denied| Box::pin(hook(ctx, denied))));
        self
    }

    /// Runs commands marked with `prefix` from messages that start with this text.
    ///
    /// This requests the message content intent, which has to be switched on in the Developer Portal.
    /// Several prefixes can be added.
    pub fn prefix(mut self, prefix: impl Into<String>) -> Self {
        self.prefixes.fixed.push(prefix.into());
        self
    }

    /// Gives each guild prefixes of its own, for example from a database. Return none for a guild that has
    /// not chosen any, and those from [`prefix`](Self::prefix) count. The guild is `None` in direct messages.
    ///
    /// The answer is remembered for a minute. Call [`Client::forget_prefixes`] when it changes. If the function
    /// fails, the error is logged, and the prefixes from [`prefix`](Self::prefix) count.
    pub fn prefixes<F, Fut, P>(mut self, prefixes: F) -> Self
    where
        F: Fn(Client<S>, Option<GuildId>) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<P>> + Send + 'static,
        P: Into<Prefixes>,
    {
        self.prefixes.ask = Some(Box::new(move |client, guild| {
            let asked = prefixes(client, guild);
            Box::pin(async { asked.await.map(Into::into) })
        }));
        self
    }

    /// Lets some messages run commands without any prefix. The function decides for each message that starts
    /// with the name of a command.
    pub fn prefix_optional<F, Fut>(mut self, optional: F) -> Self
    where
        F: Fn(Client<S>, Arc<MessageCreate>) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = bool> + Send + 'static,
    {
        self.prefixes.optional = Some(Box::new(move |client, message| Box::pin(optional(client, message))));
        self
    }

    /// Also runs prefix commands from messages that start with a mention of the bot, such as `@Bot ban`.
    ///
    /// Without other prefixes, this does not need the message content intent.
    pub fn mention_prefix(mut self) -> Self {
        self.prefixes.mention = true;
        self
    }

    /// Makes no difference between capital and small letters in prefixes and in the names of prefix commands.
    pub fn ignore_case(mut self) -> Self {
        self.prefixes.ignore_case = true;
        self
    }

    /// Asks for options that were left out of a prefix command, with a menu, buttons or a form, instead of saying
    /// that they are missing.
    pub fn ask_missing(mut self) -> Self {
        self.prefixes.ask_missing = true;
        self
    }

    /// Runs a prefix command again if its message is edited within this time, such as after a typing mistake. The
    /// new answer replaces the old one. The bot remembers its answers in memory, so after a restart it sends a new
    /// one.
    pub fn edited_commands(mut self, within: Duration) -> Self {
        self.prefixes.habits.edited = Some(within);
        self
    }

    /// Deletes the answers to a prefix command when its message is deleted within an hour.
    pub fn delete_answers(mut self) -> Self {
        self.prefixes.habits.delete_answers = true;
        self
    }

    /// Deletes the message with a prefix command once it ran. The bot needs the permission to manage messages.
    pub fn remove_command_messages(mut self) -> Self {
        self.prefixes.habits.remove_commands = true;
        self
    }

    /// How prefix commands answer the user alone: what to do with ephemeral messages, which Discord only has for
    /// interactions. Without this, everybody sees them.
    pub fn private_answers(mut self, answers: PrivateAnswers) -> Self {
        self.prefixes.habits.private = answers;
        self
    }

    /// Lets these bots and webhooks use prefix commands. Otherwise they are ignored, so that two bots cannot keep
    /// answering each other. A webhook has the same ID as the author of its messages.
    pub fn allow_bots(mut self, bots: impl IntoIterator<Item = impl Into<UserId>>) -> Self {
        self.prefixes.bots.extend(bots.into_iter().map(Into::into));
        self
    }

    /// Runs when a message has a prefix, but no command follows. It knows the commands with a similar name.
    /// Without it, such messages are ignored.
    ///
    /// Global middleware does not run for these messages.
    pub fn on_unknown_command<F, Fut>(mut self, hook: F) -> Self
    where
        F: Fn(Client<S>, UnknownCommand) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result> + Send + 'static,
    {
        self.on_unknown = Some(Box::new(move |client, unknown| Box::pin(hook(client, unknown))));
        self
    }

    /// Keeps what Discord sends. See [`cache`](crate::cache) for what is possible.
    ///
    /// Call it several times to keep some things in one place and some in another.
    pub fn cache<C>(mut self, caching: Caching<C>) -> Self {
        let result = self.caches.add(caching);
        self.check(result);
        self
    }

    /// Counts [`cooldowns`](crate::cooldown) somewhere else than in memory, such as in Redis.
    ///
    /// If the place does not answer, commands run without a cooldown.
    pub fn cooldowns(mut self, store: impl CooldownStore) -> Self {
        self.cooldowns = Box::new(store);
        self
    }

    /// Keeps [stashed](crate::stash) values somewhere else than in memory, such as in Redis.
    pub fn stash(mut self, store: impl StashStore) -> Self {
        self.stash = Box::new(store);
        self
    }

    /// Where tasks, jobs and settings are remembered, such as in a file or in Redis. See
    /// [`storage`](crate::storage).
    pub fn storage(mut self, storage: impl Storage) -> Self {
        self.storage = Box::new(storage);
        self
    }

    /// Chooses the language to answer somebody in, for example from the [`settings`](crate::settings) of their
    /// server. `None` leaves it to what Discord says. See [`BaseContext::languages`].
    pub fn language<F, Fut>(mut self, choose: F) -> Self
    where
        F: Fn(BaseContext<S>) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Option<Locale>> + Send + 'static,
    {
        self.language = Some(Box::new(move |ctx| Box::pin(choose(ctx))));
        self
    }

    /// Acts as if everybody had bought everything, for development: `unlock_premium(cfg!(debug_assertions))`. See
    /// [`premium`](crate::premium).
    pub fn unlock_premium(mut self, unlock: bool) -> Self {
        self.premium_unlocked = unlock;
        self
    }

    /// Gives the bot another clock, for tests.
    pub fn clock(mut self, clock: Clock) -> Self {
        self.clock = clock;
        self
    }

    fn add_kind(&mut self, kind: impl Kind<S> + 'static) {
        if self.kinds.iter().any(|other| other.table() == kind.table()) {
            self.problems.push(format!("two kinds of work are called `{}`", kind.table()));
        }
        self.kinds.push(Arc::new(kind));
    }

    /// Adds a kind of work for later. See [`schedule`](crate::schedule).
    pub fn task<T: Task<S>>(mut self) -> Self {
        self.add_kind(TaskKind::<T>::new());
        self
    }

    /// Adds long work that runs in the background. See [`jobs`](crate::jobs).
    pub fn job<J: Job<S>>(mut self) -> Self {
        self.add_kind(JobKind::<J>::new());
        self
    }

    /// Does something again and again. See [`schedule`](crate::schedule).
    ///
    /// The name is under which the [`storage`](Self::storage) remembers the next time. If that has passed while the
    /// bot was off, it happens once at the start.
    pub fn every<F, Fut>(mut self, name: impl Into<String>, every: Every, work: F) -> Self
    where
        F: Fn(Client<S>) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result> + Send + 'static,
    {
        let work = Box::new(move |client| -> BoxFuture<'static, Result> { Box::pin(work(client)) });
        let name = name.into();
        if self.every.iter().any(|other| other.name == name) {
            self.problems.push(format!("two `every` are called `{name}`"));
        }
        self.every.push(Recurring { name, every, work });
        self
    }

    /// Signs custom IDs with this secret instead of the bot's token. Buttons with `signed` or `owner_only` then
    /// go on working after the token was reset. Use at least 32 random bytes, and keep them like the token.
    pub fn signing_key(mut self, secret: impl Into<Vec<u8>>) -> Self {
        let secret = secret.into();
        if secret.len() < 16 {
            self.problems.push("the signing key is too short, use at least 32 random bytes".into());
        }
        self.signing_key = Some(secret);
        self
    }

    /// Requests more intents than the event handlers need.
    pub fn intents(mut self, intents: Intents) -> Self {
        self.intents |= intents;
        self
    }

    /// Sets the status and activity to start with.
    pub fn presence(mut self, presence: UpdatePresence) -> Self {
        self.presence = Some(presence);
        self
    }

    /// Runs the bot together with other processes. See [`cluster`](crate::cluster).
    pub fn cluster(mut self, cluster: Cluster) -> Self {
        self.cluster = Some(cluster);
        self
    }

    /// Answers a [`Question`] that a process of the cluster asks with [`Peers::ask`] or [`Client::ask_guild`].
    ///
    /// Only processes with the same bot token can ask.
    pub fn on_ask<Q, F, Fut>(mut self, handler: F) -> Self
    where
        Q: Question,
        F: Fn(Client<S>, Q) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<Q::Answer>> + Send + 'static,
    {
        let handler = Arc::new(handler);
        let answer: Answerer<S> = Arc::new(move |client, data| {
            let handler = handler.clone();
            Box::pin(async move { Ok(crate::model::to_value(&handler(client, serde_json::from_value(data)?).await?)?) })
        });
        if self.questions.insert(Q::NAME.to_owned(), answer).is_some() {
            self.problems.push(format!("there are two handlers for the question `{}`", Q::NAME));
        }
        self
    }

    /// Whether to connect to the gateway, which is the default.
    ///
    /// Without it, the bot only gets what arrives over HTTP: see [`endpoint`](crate::endpoint).
    pub fn gateway(mut self, connect: bool) -> Self {
        self.gateway = connect;
        self
    }

    /// Sets the number of shards. Without it, Discord's recommendation is used.
    pub fn shards(mut self, shards: u32) -> Self {
        self.shards = Some(shards);
        self
    }

    /// Adds shards on its own when the bot has more than 2,000 servers for each. It looks once an hour, and uses
    /// [`Client::reshard`] with the number that Discord recommends. Not in a [`cluster`](crate::cluster).
    pub fn auto_reshard(mut self) -> Self {
        self.auto_reshard = true;
        self
    }

    /// Keeps the sessions of the shards in a file, so that a restart goes on where the bot was. Discord then sends
    /// what happened in between, and no event is lost if the bot is back within a minute or two. Without it, a start
    /// takes longer and everything until then is gone. A [`cluster`](crate::cluster) does this anyway.
    ///
    /// Discord does not send the servers again to a session that goes on. So keep the cache over the restart too, with
    /// [`InMemory::saved_in`](crate::cache::InMemory::saved_in) or Redis, if you use it. Handlers of `Ready` and
    /// [`GuildsLoaded`](crate::app_event::GuildsLoaded) are not called then.
    ///
    /// The file is encrypted with a key made from the token. After a crash, events of the last two seconds may come
    /// twice.
    pub fn keep_sessions(mut self, file: impl Into<PathBuf>) -> Self {
        self.keep_sessions = Some(file.into());
        self
    }

    /// Sets how many handlers may run at once, 4096 by default. Further events wait in a queue, and
    /// when that is full, the bot stops reading events until handlers finish.
    pub fn max_handlers(mut self, handlers: usize) -> Self {
        self.max_handlers = handlers.clamp(1, Semaphore::MAX_PERMITS);
        self
    }

    /// Registers global commands in one guild instead, for development.
    ///
    /// They stay there when the bot starts without this, next to the global ones.
    /// [`dev_guild_if`](Self::dev_guild_if) also cleans up.
    pub fn dev_guild(self, guild: impl Into<GuildId>) -> Self {
        self.dev_guild_if(true, guild)
    }

    /// Like [`dev_guild`](Self::dev_guild) while you develop. Otherwise, it registers global commands, and
    /// deletes the copies that development left in the guild. So the same code works in both cases:
    ///
    /// ```
    /// # let bot = kido_core::client::Client::builder("token");
    /// bot.dev_guild_if(cfg!(debug_assertions), 123456789012345678)
    /// # ;
    /// ```
    pub fn dev_guild_if(mut self, developing: bool, guild: impl Into<GuildId>) -> Self {
        let guild = Some(guild.into());
        (self.target.dev_guild, self.target.clean) = if developing { (guild, None) } else { (None, guild) };
        self
    }

    /// Handles slash and menu commands that the bot does not have as a type, such as those that a server made
    /// for itself. [`BaseContext::name`] and [`BaseContext::options`] say what was used. Middleware for
    /// everything runs first.
    ///
    /// Register them with [`Http::create_guild_application_command`]. With this hook, registering the bot's own
    /// commands leaves others in a guild as they are. Global ones are still deleted.
    pub fn on_other_command<F, Fut>(mut self, hook: F) -> Self
    where
        F: Fn(BaseContext<S>) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result> + Send + 'static,
    {
        self.on_other = Some(Arc::new(move |ctx| Box::pin(hook(ctx))));
        self.target.keep_others = true;
        self
    }

    /// Whether to register commands with Discord on start, which is the default.
    pub fn register_commands(mut self, register: bool) -> Self {
        self.register = register;
        self
    }

    /// Changes how REST requests are sent: how long they may take, how often they are repeated, and how many may
    /// wait for a rate limit.
    ///
    /// ```
    /// # use kido_core::client::Client;
    /// let bot = Client::builder("token").http(|http| http.retries(5).most_waiting(10_000));
    /// ```
    pub fn http(mut self, settings: impl FnOnce(HttpBuilder) -> HttpBuilder + Send + 'static) -> Self {
        self.http = Some(Box::new(settings));
        self
    }

    /// Sends REST requests to another server, such as a proxy.
    pub fn api_url(mut self, url: impl Into<String>) -> Self {
        self.api_url = Some(url.into());
        self
    }

    /// Sets who is notified by messages that do not say. Without it, users and roles are, and `@everyone`
    /// and `@here` are not. A single message can differ with
    /// [`CreateMessage::allowed_mentions`](crate::model::CreateMessage::allowed_mentions).
    pub fn allowed_mentions(mut self, mentions: AllowedMentions) -> Self {
        self.mentions = mentions;
        self
    }

    /// Adds a plugin.
    pub fn plugin(self, plugin: impl Plugin<S>) -> Self {
        plugin.install(self)
    }

    /// Keeps a value for handlers, which read it with [`Client::extension`]. This is for plugins. The
    /// bot's own data belongs in [`ClientBuilder::state`].
    pub fn extension<T: Send + Sync + 'static>(mut self, value: T) -> Self {
        if self.extensions.insert(TypeId::of::<T>(), Box::new(value)).is_some() {
            self.problems.push(format!("`{}` was added twice", std::any::type_name::<T>()));
        }
        self
    }

    /// Reports a mistake in the settings of a plugin. The bot then does not start, and the error lists it.
    pub fn problem(mut self, problem: impl Into<String>) -> Self {
        self.problems.push(problem.into());
        self
    }

    /// The bot's token, for plugins that have to keep it out of what they show. Never log it.
    pub fn token(&self) -> &str {
        &self.token
    }

    /// Calls a function with every event as Discord sent it, before it is parsed. It runs on the
    /// shard's own task, so it has to be quick.
    pub fn observe_events(mut self, observer: impl Fn(&RawEvent<'_>) + Send + Sync + 'static) -> Self {
        self.wanted.observers.push(Box::new(observer));
        self
    }

    /// Calls a function after every attempt to send a REST request.
    pub fn observe_requests(mut self, observer: impl Fn(&RequestInfo<'_>) + Send + Sync + 'static) -> Self {
        self.request_observers.push(Box::new(observer));
        self
    }

    /// Calls a function after every middleware.
    pub fn observe_middleware(mut self, observer: impl Fn(&MiddlewareInfo<'_>) + Send + Sync + 'static) -> Self {
        self.middleware_observers.push(Box::new(observer));
        self
    }

    /// Calls a function with every error of a handler, before [`on_error`](Self::on_error). Unlike that, it replaces
    /// nothing, so a plugin can count or report errors with it.
    pub fn observe_errors(mut self, observer: impl Fn(&ErrorContext<S>, &Error) + Send + Sync + 'static) -> Self {
        self.error_observers.push(Box::new(observer));
        self
    }

    /// Runs once before the first event is handled. An error stops the bot.
    pub fn on_start<F, Fut>(mut self, hook: F) -> Self
    where
        F: FnOnce(Client<S>) -> Fut + Send + 'static,
        Fut: Future<Output = Result> + Send + 'static,
    {
        self.start_hooks.push(Box::new(move |client| Box::pin(hook(client))));
        self
    }

    /// Runs once after the last handler, when the bot stops.
    pub fn on_stop<F, Fut>(mut self, hook: F) -> Self
    where
        F: FnOnce(Client<S>) -> Fut + Send + 'static,
        Fut: Future<Output = Result> + Send + 'static,
    {
        self.stop_hooks.push(Box::new(move |client| Box::pin(hook(client))));
        self
    }

    /// Like [`on_stop`](Self::on_stop), but before everything that was added until now.
    #[cfg(feature = "voice")]
    pub(crate) fn on_stop_first<F, Fut>(mut self, hook: F) -> Self
    where
        F: FnOnce(Client<S>) -> Fut + Send + 'static,
        Fut: Future<Output = Result> + Send + 'static,
    {
        self.stop_hooks.insert(0, Box::new(move |client| Box::pin(hook(client))));
        self
    }

    /// Everything here would silently do nothing.
    fn check_without_gateway(&mut self) {
        let over_http = |kind: &EventKind| *kind == InteractionCreate::KIND || EventKind::WEBHOOK.contains(kind);
        for (kind, handlers) in EventKind::ALL.iter().zip(&self.events) {
            if !handlers.is_empty() && !over_http(kind) {
                self.problems.push(format!("{} only comes through the gateway, which is switched off", kind.name()));
            }
        }
        if self.prefixes.any() {
            self.problems.push("prefix commands need the gateway, which is switched off".into());
        }
        if !self.caches.is_empty() {
            self.problems.push("the cache is filled by the gateway, which is switched off".into());
        }
    }

    /// Finds mistakes before anything is sent, and settles what to ask the gateway for.
    fn prepare(&mut self) -> Result<(), ClientError> {
        if self.token.trim().is_empty() {
            self.problems.push("the bot token is empty".into());
        }
        if self.prefixes.fixed.iter().any(|prefix| prefix.trim().is_empty()) {
            self.problems.push("a prefix is empty, so every message would be a command".into());
        }
        if self.prefixes.ignore_case {
            let problems = self.routes.ignore_case();
            self.problems.extend(problems);
        }
        if !self.prefixes.any() {
            let unreachable = self.routes.commands.values().filter(|route| !route.slash);
            let problem = |name| format!("`{name}` has `prefix_only`, but the bot has no prefix");
            self.problems.extend(unreachable.map(|route| problem(route.name)));
        }
        if self.cluster.is_some() && (self.auto_reshard || self.keep_sessions.is_some()) {
            self.problems.push("`auto_reshard` and `keep_sessions` are for a bot without a cluster".into());
        }
        self.problems.extend(self.old_checks.iter().filter_map(|check| check(&self.caches).err()));
        if !self.gateway {
            self.check_without_gateway();
        }
        if !self.problems.is_empty() {
            return Err(ClientError::Setup(std::mem::take(&mut self.problems)));
        }
        self.intents |= self.caches.want(&mut self.wanted);
        if !self.routes.is_empty() {
            self.wanted.add::<InteractionCreate>();
        }
        if self.prefixes.any() {
            if self.routes.prefixed.is_empty() {
                tracing::warn!("a prefix is set, but no command is marked with `#[command(prefix)]`");
            }
            self.wanted.add::<MessageCreate>();
            if self.prefixes.habits.edited.is_some() {
                self.wanted.add::<MessageUpdate>();
            }
            if self.prefixes.habits.delete_answers {
                self.wanted.add::<MessageDelete>();
                self.wanted.add::<MessageDeleteBulk>();
            }
            self.intents |= Intents::GUILD_MESSAGES | Intents::DIRECT_MESSAGES;
            if self.prefixes.needs_content() {
                self.intents |= Intents::MESSAGE_CONTENT;
            }
        }
        let privileged = self.intents & Intents::PRIVILEGED;
        if !privileged.is_empty() {
            let names: Vec<_> = privileged.iter_names().map(|(name, _)| name).collect();
            tracing::warn!(
                "this bot needs privileged intents, switch them on in the Developer Portal: {}",
                names.join(", ")
            );
        }
        let reads_messages = [MessageCreate::KIND as usize, MessageUpdate::KIND as usize].into_iter().any(|kind| {
            self.events.get(kind).is_some_and(|handlers| !handlers.is_empty())
                || self.with_old.get(kind).is_some_and(|handlers| !handlers.is_empty())
        });
        if reads_messages && !self.intents.contains(Intents::MESSAGE_CONTENT) {
            tracing::warn!(
                "message content is empty without `Intents::MESSAGE_CONTENT`, except in DMs and mentions of the bot"
            );
        }
        Ok(())
    }

    /// Starts the bot and returns once its shards are connecting.
    ///
    /// [`Running::run`] then keeps it going until it is told to stop.
    pub async fn start(mut self) -> Result<Running<S>, ClientError> {
        self.prepare()?;
        self = self.on_ask(async |client, Click(body)| client.take_click(&body).await);
        let mut http = Http::builder(&self.token).allowed_mentions(self.mentions);
        if let Some(settings) = self.http {
            http = settings(http);
        }
        // `cargo kido play` sets this. It only works for this computer, so nobody can lead the token away with it.
        let is_here = |url: &String| url.starts_with("http://127.0.0.1:") && !url.contains('@');
        let local = || std::env::var("KIDO_API_URL").ok().filter(is_here);
        if let Some(url) = self.api_url.clone().or_else(local) {
            http = http.base_url(&url);
        }
        if !self.request_observers.is_empty() {
            let observers = self.request_observers;
            http = http.observer(move |info| observers.iter().for_each(|observe| observe(info)));
        }
        if let Some(cluster) = &self.cluster {
            http = http.hub(cluster.hub.clone());
        }
        let http = http.build();
        let failed = |doing| move |source| ClientError::Http { doing, source };
        let application = http.get_my_application().await.map_err(failed("get the application"))?;
        let command_ids = match self.register {
            true => register::register(&http, application.id, &self.routes, self.target).await?,
            false => Default::default(),
        };
        let (stop, stopped) = watch::channel(false);
        let collectors = Collectors::default();
        self.wanted.collecting = collectors.collecting.clone();
        let wanted = Arc::new(self.wanted);
        let token: Box<str> = self.token.trim().trim_start_matches("Bot ").into();
        let signing_key = self.signing_key.unwrap_or_else(|| token.as_bytes().to_vec());
        let cluster = self.cluster.map(|cluster| {
            let seal = Seal::new(&token);
            (cluster.clone(), Peers::new(cluster.hub, seal.clone()), seal)
        });
        let peers = cluster.as_ref().map(|(_, peers, _)| peers.clone());
        let mut dispatchers = JoinSet::new();
        let Started { shards, mut queues, sets, tasks } = if self.gateway {
            let gateway = http.get_gateway_bot().await.map_err(failed("get the gateway address"))?;
            let (intents, presence) = (self.intents, self.presence);
            let shards = match (&cluster, self.shards) {
                (Some((cluster, ..)), None) => {
                    let agreed = super::peers::agree_on_shards(&*cluster.hub, gateway.shards).await;
                    let agreed = agreed.map_err(ClientError::Cluster)?;
                    dispatchers.spawn(super::peers::keep_agreement(cluster.hub.clone(), agreed, stopped.clone()));
                    Some(agreed)
                }
                (_, shards) => shards,
            };
            // `cargo kido dev` sets this. A cache in memory would stay empty, because Discord sends the servers only once.
            let during_development = || {
                let file =
                    std::env::var_os("KIDO_DEV_SESSIONS").filter(|_| cluster.is_none() && self.caches.is_empty());
                file.map(PathBuf::from)
            };
            let keep =
                self.keep_sessions.or_else(during_development).map(|file| gateway::Keep::new(file, Seal::new(&token)));
            let settings = gateway::Settings { token, intents, presence, shards, cluster, keep };
            gateway::start(&gateway, settings, wanted.clone(), &stopped)
        } else {
            if let Some((cluster, peers, _)) = cluster {
                dispatchers.spawn(super::peers::announce(cluster.lease, peers, stopped.clone()));
            }
            let (_, sets) = mpsc::unbounded_channel();
            Started { shards: Shards::none(), queues: Vec::new(), sets, tasks: JoinSet::new() }
        };
        // Requests over HTTP are one more source of events.
        let (requests, received) = mpsc::channel(EVENT_QUEUE);
        queues.push(received.into());
        let over_http = Arc::new(Requests::new(peers.is_some()));
        let intake = Intake::new(&requests, wanted, over_http.clone());

        let changed: Answerer<S> = Arc::new(|client, data| {
            Box::pin(async move {
                client.shared().settings.forget(&serde_json::from_value(data)?);
                Ok(serde_json::Value::Null)
            })
        });
        self.questions.insert(settings::CHANGED.to_owned(), changed);
        let user_id = application.bot.as_ref().map_or(UserId::new(application.id.get()), |bot| bot.id);
        self.caches.set_bot(user_id);
        let (spawner, spawned) = mpsc::unbounded_channel();
        let client = Client(Arc::new(Shared {
            http,
            shards,
            application_id: application.id,
            user_id,
            owners: application.owners().into(),
            state: self.state,
            intents: self.intents,
            routes: self.routes,
            collectors,
            caches: self.caches,
            prefixes: self.prefixes,
            hidden: Arc::default(),
            trail: Default::default(),
            loaded: Default::default(),
            tasks: spawner,
            peers,
            questions: self.questions,
            over_http,
            target: self.target,
            command_ids: RwLock::new(command_ids),
            extensions: self.extensions,
            typing: Typing::default(),
            running: Arc::default(),
            cooldowns: self.cooldowns,
            stash: self.stash,
            storage: self.storage,
            settings: Default::default(),
            locks: Default::default(),
            webhooks: Default::default(),
            clock: self.clock,
            planned: Default::default(),
            signer: Signer::new(&signing_key),
            on_denied: self
                .on_denied
                .unwrap_or_else(|| Box::new(|ctx, denied| Box::pin(default_denied_hook(ctx, denied)))),
            language: self.language,
            style: self.style,
            premium_unlocked: self.premium_unlocked,
            middleware_observers: self.middleware_observers,
            stop,
        }));
        if self.auto_reshard && self.gateway {
            client.spawn("auto_reshard", super::reshard::follow_growth(client.clone()));
        }
        for hook in self.start_hooks {
            hook(client.clone()).await.map_err(ClientError::Hook)?;
        }
        // A bot that looks at every interaction itself may still answer.
        let handles_interactions = self.events.get(InteractionCreate::KIND as usize).is_some_and(|all| !all.is_empty());
        let dispatch = Arc::new(Dispatch {
            answer_expired: self.answer_expired.unwrap_or(!handles_interactions),
            auto_defer: self.auto_defer,
            check_autocomplete: self.check_autocomplete,
            on_finish: self.on_finish,
            on_other: self.on_other,
            events: self.events.into_iter().map(|all| all.into_iter().map(Listener::from).collect()).collect(),
            with_old: self.with_old,
            app_events: self.app_events,
            middleware: self.middleware,
            switches: self.switches,
            on_error: self.on_error.unwrap_or_else(|| Box::new(|ctx, error| Box::pin(default_error_hook(ctx, error)))),
            error_observers: self.error_observers,
            slow_after: self.slow_after,
            on_unknown: self.on_unknown,
            slots: Arc::new(Semaphore::new(self.max_handlers)),
        });
        if !self.every.is_empty() {
            self.kinds.push(Arc::new(EveryKind(self.every)));
        }
        let reporter = dispatch.clone();
        let report: schedule::Report<S> = Arc::new(move |client, name, error| {
            let reporter = reporter.clone();
            Box::pin(async move { reporter.report(client, None, &name, Err(error)).await })
        });
        let prepared = schedule::prepare(&client, &self.kinds).await;
        dispatchers.spawn(schedule::run(client.clone(), self.kinds, prepared, report));
        dispatchers.spawn(super::peers::run(client.clone()));
        dispatchers.spawn(dispatch::run_tasks(client.clone(), dispatch.clone(), spawned));
        for queue in queues {
            dispatchers.spawn(dispatch::run(client.clone(), dispatch.clone(), queue));
        }
        dispatchers.spawn(dispatch::run_sets(client.clone(), dispatch.clone(), sets));
        let stopping = client.clone();
        dispatchers.spawn(async move {
            stopping.stopping().await;
            drop(requests);
        });
        let public_key = application.verify_key.unwrap_or_default();
        Ok(Running { client, shards: tasks, dispatchers, stop_hooks: self.stop_hooks, intake, public_key })
    }

    /// Runs the bot until Ctrl+C, SIGTERM, [`Client::stop`] or an error that reconnecting cannot fix.
    pub async fn run(self) -> Result {
        Ok(self.start().await?.run().await?)
    }
}

/// The handlers for one kind of event.
fn at_kind<T>(handlers: &mut Vec<Vec<T>>, kind: EventKind) -> &mut Vec<T> {
    let index = kind as usize;
    if handlers.len() <= index {
        handlers.resize_with(index + 1, Vec::new);
    }
    #[allow(clippy::indexing_slicing, reason = "the list was just made long enough")]
    &mut handlers[index]
}

async fn default_error_hook<S: State>(ctx: ErrorContext<S>, error: Error) {
    tracing::error!(handler = ctx.name, code = %ctx.code, "{}", with_causes(&error));
    let code = ctx.code;
    if let Some(ctx) = ctx.context {
        // Problems with the answer itself are logged there.
        let _ = ctx.tell(Denied::Failed(code)).await;
    }
}

async fn default_denied_hook<S: State>(ctx: BaseContext<S>, denied: Denied) -> Result {
    let message = match (ctx.client().own_style(), &denied) {
        (None, _) => CreateMessage::new().content(denied.to_string()),
        (Some(style), Denied::Failed(_)) => style.error(denied.to_string()).into(),
        (Some(style), _) => style.warning(denied.to_string()).into(),
    };
    let mut message = message.allowed_mentions(AllowedMentions::none());
    if let Denied::NotPremium(sku) = denied {
        message = message.component(ActionRow::new([Button::premium(sku)]));
    }
    // For a prefix command, such a text is no secret. It is only worth hiding by taking it away again.
    let brief = matches!(ctx.client().habits().private, PrivateAnswers::DeleteAfter(_));
    ctx.reply(if ctx.interaction().is_some() || brief { message.ephemeral() } else { message }).await?;
    Ok(())
}
