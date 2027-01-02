//! The bot itself: settings, start and shutdown, and the handle that handlers use.

mod answers;
mod audit;
mod builder;
mod dispatch;
mod members;
mod peers;
mod prefix;
mod prefixes;
mod reader;
mod register;
mod reshard;
pub(crate) mod routes;
mod streams;
mod webhook;

use std::any::{Any, TypeId};
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::sync::{Arc, Mutex, PoisonError, RwLock};
use std::time::Duration;

use serde::Serialize;
use tokio::sync::{Notify, mpsc, watch};
use tokio::task::JoinSet;
use tokio::time::timeout;

pub use answers::PrivateAnswers;
pub(crate) use answers::{Earlier, Hidden, apply};
pub use audit::Audited;
pub use builder::ClientBuilder;
pub(crate) use dispatch::catch_panic;
pub use dispatch::{Ending, Finished};
pub use members::Members;
pub use peers::Totals;
pub use prefixes::{Prefixes, UnknownCommand};
pub use register::CommandChanges;
pub use routes::RouteInfo;
#[doc(hidden)]
pub use routes::{guard, run_subcommand};
pub(crate) use routes::{parse_component, parse_modal};

use crate::access;
use crate::app_event::{AppEvent, Emitted, GuildsLoaded};
use crate::cache::Caches;
use crate::clock::Clock;
use crate::cluster::{HubError, Peers};
use crate::collector::Collectors;
use crate::command::{CommandInfo, Typing};
use crate::component::{Component, Sign, Signed};
use crate::context::BaseContext;
use crate::cooldown::AnyCooldowns;
use crate::denied::Denied;
use crate::endpoint::{Endpoint, PublicKey};
use crate::gateway::{GatewayError, ShardInfo, ShardStatus, Shards};
use crate::http::{Http, HttpError, Raw};
use crate::lock::Locks;
use crate::middleware::MiddlewareInfo;
use crate::model::{ApplicationId, ChannelId, CommandType, GuildId, Intents, Locale, Permissions, UserId};
use crate::monitor::ErrorCode;
use crate::settings::SettingsCache;
use crate::signature::Signer;
use crate::stash::AnyStash;
use crate::storage::AnyStorage;
use crate::style::Style;
use crate::{BoxFuture, Error, webhooks};
use prefixes::PrefixRules;
use register::{CommandIds, Target};
use routes::Routes;
use webhook::{Intake, Requests};

/// Topic of events from other processes, followed by their name.
const SHARED: &str = "kido.event.";
/// How long handlers may finish their work when the bot stops.
pub(crate) const GRACE: Duration = Duration::from_secs(10);

/// A handle to the running bot. Clones refer to the same bot.
///
/// [`Client::builder`] is where every bot starts.
pub struct Client<S = ()>(Arc<Shared<S>>);

pub(crate) struct Shared<S> {
    http: Http,
    shards: Shards,
    application_id: ApplicationId,
    user_id: UserId,
    owners: Box<[UserId]>,
    state: S,
    pub intents: Intents,
    pub routes: Routes<S>,
    pub collectors: Collectors<S>,
    pub caches: Caches,
    prefixes: PrefixRules<S>,
    hidden: Arc<Hidden>,
    tasks: mpsc::UnboundedSender<Task>,
    trail: audit::Trail,
    /// Shards that have received their guilds.
    loaded: Mutex<HashSet<u32>>,
    peers: Option<Peers>,
    questions: peers::Questions<S>,
    over_http: Arc<Requests>,
    target: Target,
    command_ids: RwLock<CommandIds>,
    extensions: Extensions,
    pub typing: Typing,
    /// Handlers that may run only once at a time and do.
    pub running: Arc<Mutex<HashSet<String>>>,
    cooldowns: Box<dyn AnyCooldowns>,
    stash: Box<dyn AnyStash>,
    storage: Box<dyn AnyStorage>,
    pub settings: SettingsCache,
    pub locks: Locks,
    pub webhooks: webhooks::Known,
    clock: Clock,
    /// Something was added to the storage that may be due soon.
    pub planned: Notify,
    pub signer: Signer,
    on_denied: DeniedHook<S>,
    pub language: Option<LanguageHook<S>>,
    pub style: Option<Style>,
    pub premium_unlocked: bool,
    middleware_observers: Vec<MiddlewareObserver>,
    stop: watch::Sender<bool>,
}

/// What runs beside the gateway's events.
enum Task {
    /// Some work, with a name for errors.
    Work(String, BoxFuture<'static, crate::Result>),
    Event(Emitted),
}
/// What plugins share with their handlers, one value per type.
type Extensions = HashMap<TypeId, Box<dyn Any + Send + Sync>>;
type MiddlewareObserver = Box<dyn Fn(&MiddlewareInfo<'_>) + Send + Sync>;
type DeniedHook<S> = Box<dyn Fn(BaseContext<S>, Denied) -> BoxFuture<'static, crate::Result> + Send + Sync>;
pub(crate) type LanguageHook<S> = Box<dyn Fn(BaseContext<S>) -> BoxFuture<'static, Option<Locale>> + Send + Sync>;
type Hook<S> = Box<dyn FnOnce(Client<S>) -> BoxFuture<'static, crate::Result> + Send>;

impl<S> Clone for Client<S> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<S> AsRef<Http> for Client<S> {
    fn as_ref(&self) -> &Http {
        self.http()
    }
}

impl<S> fmt::Debug for Client<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Client").field("application_id", &self.0.application_id).finish_non_exhaustive()
    }
}

impl Client {
    /// Starts to describe a bot. The token comes from the Bot page in the Developer Portal.
    pub fn builder(token: impl Into<String>) -> ClientBuilder<()> {
        ClientBuilder::new(token.into())
    }
}

impl<S> Client<S> {
    /// The REST client.
    pub fn http(&self) -> &Http {
        &self.0.http
    }

    /// Requests to any route, for what Discord added after this version of Kido.
    pub fn api(&self) -> Raw<'_> {
        self.0.http.raw()
    }

    /// The gateway connections.
    pub fn shards(&self) -> &Shards {
        &self.0.shards
    }

    /// The other processes of the bot, if it runs as a [`cluster`](crate::cluster).
    pub fn peers(&self) -> Option<&Peers> {
        self.0.peers.as_ref()
    }

    /// The bot's state.
    pub fn state(&self) -> &S {
        &self.0.state
    }

    /// What the bot keeps, from [`ClientBuilder::cache`].
    pub fn cache(&self) -> &Caches {
        &self.0.caches
    }

    /// ID of the application.
    pub fn application_id(&self) -> ApplicationId {
        self.0.application_id
    }

    /// ID of the bot's user. Old applications have a different application ID.
    pub fn user_id(&self) -> UserId {
        self.0.user_id
    }

    /// The owner of the application, or the members of its team who may change it, as of the start.
    pub fn owners(&self) -> &[UserId] {
        &self.0.owners
    }

    /// What a member may do in a channel, from the cache, or from Discord if something is missing there.
    ///
    /// [`Caching::keep_permissions`](crate::cache::Caching::keep_permissions) keeps what this needs. Members other
    /// than the bot are only known if the bot keeps [`Member`](crate::model::Member).
    pub async fn permissions(
        &self,
        guild: GuildId,
        channel: ChannelId,
        user: UserId,
    ) -> Result<Permissions, HttpError> {
        access::permissions(self, guild, channel, user, None).await
    }

    /// Whether the highest role of one member is above that of another, so that they may kick, ban or time
    /// them out. The owner of the guild is above everyone, and nobody is above themselves. This says nothing
    /// about permissions.
    ///
    /// Like [`permissions`](Self::permissions), it asks Discord for what is not in the cache.
    pub async fn can_moderate(&self, guild: GuildId, actor: UserId, target: UserId) -> Result<bool, HttpError> {
        access::can_moderate(self, guild, (actor, None), (target, None)).await
    }

    /// Whether there is a handler for a component with this custom ID.
    pub(crate) fn knows_component(&self, custom_id: &str) -> bool {
        self.0.routes.components.find(custom_id).is_some()
    }

    /// Every registered command, component and modal.
    pub fn routes(&self) -> Vec<RouteInfo> {
        self.0.routes.list()
    }

    /// Every command with its description, category and [data](CommandInfo::data), sorted by name.
    pub fn commands(&self) -> Vec<&CommandInfo> {
        let mut commands: Vec<_> = self.0.routes.commands.values().map(|route| &route.info).collect();
        commands.sort_by(|a, b| a.name.cmp(&b.name));
        commands
    }

    /// What messages have to start with to run a command, from [`ClientBuilder::prefix`].
    pub fn prefixes(&self) -> &[String] {
        &self.0.prefixes.fixed
    }

    /// The same for one guild, or for direct messages. These can differ with [`ClientBuilder::prefixes`].
    pub async fn prefixes_in(&self, guild: Option<GuildId>) -> Vec<String> {
        let own = self.0.prefixes.of(self, guild).await;
        self.0.prefixes.or_fixed(&own).to_vec()
    }

    /// Asks again for the prefixes of a guild with the next message. Call it after a change, which otherwise
    /// takes up to a minute to work.
    pub fn forget_prefixes(&self, guild: GuildId) {
        self.0.prefixes.forget(Some(guild));
    }

    /// The clock that the bot goes by, from [`ClientBuilder::clock`].
    pub fn clock(&self) -> &Clock {
        &self.0.clock
    }

    /// The value of this type from [`ClientBuilder::extension`].
    pub fn extension<T: Send + Sync + 'static>(&self) -> Option<&T> {
        self.0.extensions.get(&TypeId::of::<T>())?.downcast_ref()
    }

    /// Tells Discord about the bot's commands, as on start. With a guild, the global commands are
    /// registered there instead.
    pub async fn register_commands(&self, guild: Option<GuildId>) -> Result<(), ClientError> {
        let Shared { http, application_id, routes, target, .. } = &*self.0;
        let target = Target { dev_guild: guild.or(target.dev_guild), ..*target };
        let ids = register::register(http, *application_id, routes, target).await?;
        self.0.command_ids.write().unwrap_or_else(PoisonError::into_inner).extend(ids);
        Ok(())
    }

    /// What [`register_commands`](Self::register_commands) would change, without changing it. To see that before
    /// a start does it, switch that off with [`ClientBuilder::register_commands`].
    pub async fn command_changes(&self, guild: Option<GuildId>) -> Result<Vec<CommandChanges>, HttpError> {
        let Shared { http, application_id, routes, target, .. } = &*self.0;
        let target = Target { dev_guild: guild.or(target.dev_guild), ..*target };
        register::changes(http, *application_id, routes, target).await
    }

    /// Text that shows a slash command as a link, such as `</ticket close:123>`. Clicking it opens the command.
    /// The name is the full one, as in [`CommandInfo::name`]. `None` if Discord does not know the command.
    ///
    /// The IDs are known from registering. A bot that did not do that asks Discord once.
    pub async fn command_mention(&self, name: &str) -> Result<Option<String>, HttpError> {
        let Shared { http, application_id, routes, target, command_ids, .. } = &*self.0;
        let whole = name.split(' ').next().unwrap_or_default();
        let Some(route) = routes.commands.get(&(CommandType::Chat, whole)) else { return Ok(None) };
        let place = route.guild.or(target.dev_guild);
        let known =
            command_ids.read().unwrap_or_else(PoisonError::into_inner).get(&place).map(|ids| ids.get(whole).copied());
        let id = match known {
            Some(id) => id,
            None => {
                let ids = register::ids(http, *application_id, place).await?;
                let id = ids.get(whole).copied();
                command_ids.write().unwrap_or_else(PoisonError::into_inner).insert(place, ids);
                id
            }
        };
        Ok(id.map(|id| format!("</{name}:{id}>")))
    }

    /// Signs a component with `signed`, for when there is no context. See
    /// [`BaseContext::sign`](crate::context::BaseContext::sign).
    pub fn sign<C: Component>(&self, component: C) -> Signed<C> {
        const {
            assert!(
                !matches!(C::SIGN, Sign::Owner),
                "a component with `owner_only` needs its user: `client.sign_for(user, ..)`"
            );
        }
        Signed::new(self.0.signer.sign(&component.write_id(), None))
    }

    /// Signs a component so that only this user can use it.
    pub fn sign_for<C: Component>(&self, user: UserId, component: C) -> Signed<C> {
        Signed::new(self.0.signer.sign(&component.write_id(), Some(user)))
    }

    /// Runs something beside the handlers, such as a loop that checks a website. An error or panic goes to
    /// [`ClientBuilder::on_error`] with this name.
    ///
    /// When the bot stops, it ends where it waits. What has to be finished belongs in
    /// [`ClientBuilder::on_stop`].
    pub fn spawn(&self, name: impl Into<String>, task: impl Future<Output = crate::Result> + Send + 'static) {
        // Nothing listens anymore once the bot stops.
        let _ = self.0.tasks.send(Task::Work(name.into(), Box::pin(task)));
    }

    /// Hands an event of your own to its handlers from [`ClientBuilder::app_event`] in this process. They run on
    /// their own, so this does not wait for them.
    pub fn emit<E: AppEvent>(&self, event: E) {
        let _ = self.0.tasks.send(Task::Event(Emitted::new(event)));
    }

    /// Like [`emit`](Self::emit), and also hands it to the other processes of a [`cluster`](crate::cluster). Those
    /// need a handler from [`ClientBuilder::shared_event`]. Nothing tells whether they got it.
    pub async fn emit_everywhere<E: AppEvent + Serialize>(&self, event: E) -> Result<(), HubError> {
        let data = crate::model::to_value(&event).map_err(|error| HubError(error.to_string()))?;
        self.emit(event);
        match &self.0.peers {
            Some(peers) => peers.tell(&format!("{SHARED}{}", E::NAME), data).await,
            None => Ok(()),
        }
    }

    /// Waits until the bot begins to stop. Handlers that run for long can use this to finish in time.
    pub async fn stopping(&self) {
        // The sender lives as long as this handle, so there is always an answer.
        let _ = self.0.stop.subscribe().wait_for(|&stopping| stopping).await;
    }

    /// Stops the bot. Running handlers get 10 seconds to finish.
    pub fn stop(&self) {
        self.0.stop.send_replace(true);
    }

    /// Notes that there are so many shards now, and that all have their guilds.
    fn all_loaded(&self, shards: u32) {
        *self.0.loaded.lock().unwrap_or_else(PoisonError::into_inner) = (0..shards).collect();
    }

    /// Notes that a shard has its guilds, and tells whether all shards of this process do.
    fn loaded(&self, shard: Option<u32>, missing: Vec<GuildId>) -> Emitted {
        // Guilds come only from shards.
        let shard = shard.unwrap_or_default();
        let mut loaded = self.0.loaded.lock().unwrap_or_else(PoisonError::into_inner);
        loaded.insert(shard);
        let here = |shard: &ShardInfo| !matches!(shard.status, ShardStatus::Elsewhere | ShardStatus::Stopped);
        let all = self.0.shards.iter().filter(here).all(|shard| loaded.contains(&shard.id));
        Emitted::new(GuildsLoaded { shard, all, missing })
    }

    pub(crate) fn shared(&self) -> &Shared<S> {
        &self.0
    }

    pub(crate) fn stashed(&self) -> &dyn AnyStash {
        &*self.0.stash
    }

    pub(crate) fn storage(&self) -> &dyn AnyStorage {
        &*self.0.storage
    }

    pub(crate) fn cooldowns(&self) -> &dyn AnyCooldowns {
        &*self.0.cooldowns
    }

    /// The style, if the bot has one of its own.
    pub(crate) fn own_style(&self) -> Option<&Style> {
        self.0.style.as_ref()
    }

    /// Tells the user why something did not run.
    pub(crate) async fn explain(&self, ctx: BaseContext<S>, denied: Denied) -> crate::Result {
        (self.0.on_denied)(ctx, denied).await
    }

    pub(crate) fn observe_middleware(&self, info: &MiddlewareInfo<'_>) {
        for observe in &self.0.middleware_observers {
            observe(info);
        }
    }
}

/// Why a bot could not start or had to stop.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ClientError {
    /// The bot is put together wrongly. Lists every problem.
    #[error("the bot cannot start:\n- {}", .0.join("\n- "))]
    Setup(Vec<String>),
    /// A REST request during startup failed.
    #[error("could not {doing}: {source}")]
    Http {
        /// What the request was for.
        doing: &'static str,
        /// What went wrong.
        source: HttpError,
    },
    /// A shard stopped for good.
    #[error(transparent)]
    Gateway(#[from] GatewayError),
    /// The hub of the cluster cannot be reached.
    #[error("could not join the cluster: {0}")]
    Cluster(#[source] HubError),
    /// A start hook failed.
    #[error("a start hook failed: {0}")]
    Hook(#[source] Error),
}

/// Where an error came from, for [`ClientBuilder::on_error`].
#[non_exhaustive]
pub struct ErrorContext<S> {
    /// The bot.
    pub client: Client<S>,
    /// The context of the command, component or modal. `None` for event handlers and autocomplete.
    pub context: Option<BaseContext<S>>,
    /// Name of what failed, such as `ticket close`, `ticket:{id}:close` or `MESSAGE_CREATE`.
    pub name: String,
    /// What to tell the user, so that you find the error in the log.
    pub code: ErrorCode,
}

impl<S> fmt::Debug for ErrorContext<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ErrorContext").field("context", &self.context).field("name", &self.name).finish_non_exhaustive()
    }
}

/// A bot that was started with [`ClientBuilder::start`]. Dropping it stops everything at once.
pub struct Running<S> {
    client: Client<S>,
    shards: JoinSet<Result<(), GatewayError>>,
    dispatchers: JoinSet<()>,
    stop_hooks: Vec<Hook<S>>,
    intake: Intake,
    public_key: String,
}

impl<S> fmt::Debug for Running<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Running").field("client", &self.client).finish_non_exhaustive()
    }
}

impl<S> Running<S> {
    /// A handle to the bot.
    pub fn client(&self) -> &Client<S> {
        &self.client
    }

    /// Receives interactions over HTTP. See [`endpoint`](crate::endpoint).
    ///
    /// Enter the URL as "Interactions Endpoint URL" in the Developer Portal. From then on, Discord no
    /// longer sends interactions through the gateway.
    pub fn interactions(&self) -> Result<Endpoint, ClientError> {
        Ok(self.intake.clone().interactions(self.public_key()?))
    }

    /// Receives webhook events over HTTP, for the handlers from [`ClientBuilder::event`]. See
    /// [`endpoint`](crate::endpoint).
    ///
    /// Enter the URL in the Developer Portal under Webhooks and pick the events there. An event counts
    /// as received before its handler runs, so Discord does not repeat it if the handler fails.
    pub fn webhook_events(&self) -> Result<Endpoint, ClientError> {
        Ok(self.intake.clone().webhook_events(self.public_key()?))
    }

    fn public_key(&self) -> Result<PublicKey, ClientError> {
        let problem = |error| ClientError::Setup(vec![format!("Discord sent no usable public key: {error}")]);
        self.public_key.parse().map_err(problem)
    }

    /// Like [`wait`](Self::wait), and also stops the bot on Ctrl+C or SIGTERM.
    pub async fn run(self) -> Result<(), ClientError> {
        let client = self.client.clone();
        let waiting = self.wait();
        tokio::pin!(waiting);
        tokio::select! {
            result = &mut waiting => return result,
            () = shutdown_signal() => {
                tracing::info!("stopping");
                client.stop();
            }
        }
        waiting.await
    }

    /// Waits until the bot has stopped, because of [`Client::stop`] or because a shard cannot go on.
    pub async fn wait(mut self) -> Result<(), ClientError> {
        let mut result = Ok(());
        while let Some(shard) = self.shards.join_next().await {
            // A shard that panicked is reported by the runtime. The others cannot replace it.
            let ended = shard.unwrap_or(Err(GatewayError::NotRunning));
            if let (Err(error), Ok(())) = (ended, &result) {
                result = Err(error.into());
                self.client.stop();
            }
        }
        while self.dispatchers.join_next().await.is_some() {}
        for hook in self.stop_hooks {
            if let Err(error) = hook(self.client.clone()).await {
                tracing::error!(%error, "a stop hook failed");
            }
        }
        if timeout(GRACE, self.client.cache().flush()).await.is_err() {
            tracing::warn!("the last changes to the cache could not be stored in time");
        }
        result
    }
}

/// Resolves on Ctrl+C or SIGTERM.
async fn shutdown_signal() {
    let ctrl_c = async {
        if tokio::signal::ctrl_c().await.is_err() {
            std::future::pending::<()>().await;
        }
    };
    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut signal) => {
                signal.recv().await;
            }
            Err(_) => std::future::pending::<()>().await,
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        () = ctrl_c => {}
        () = terminate => {}
    }
}
