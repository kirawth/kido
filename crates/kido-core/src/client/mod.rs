//! The bot itself: settings, start and shutdown, and the handle that handlers use.

mod builder;
mod dispatch;
mod prefix;
mod register;
pub(crate) mod routes;

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::watch;
use tokio::task::JoinSet;
use tokio::time::timeout;

pub use builder::ClientBuilder;
pub use routes::RouteInfo;
#[doc(hidden)]
pub use routes::run_subcommand;
pub(crate) use routes::{parse_component, parse_modal};

use crate::cache::Caches;
use crate::collector::Collectors;
use crate::context::BaseContext;
use crate::gateway::{GatewayError, Shards};
use crate::http::{Http, HttpError, Raw};
use crate::middleware::{Cooldowns, MiddlewareInfo};
use crate::model::{ApplicationId, Intents, UserId};
use crate::{BoxFuture, Error};
use routes::Routes;

/// How long handlers may finish their work when the bot stops.
const GRACE: Duration = Duration::from_secs(10);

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
    cooldowns: Cooldowns,
    middleware_observers: Vec<MiddlewareObserver>,
    stop: watch::Sender<bool>,
}

type MiddlewareObserver = Box<dyn Fn(&MiddlewareInfo<'_>) + Send + Sync>;
type Hook<S> = Box<dyn FnOnce(Client<S>) -> BoxFuture<'static, crate::Result> + Send>;

impl<S> Clone for Client<S> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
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

    /// The owner of the application, or the members of the team that owns it.
    pub fn owners(&self) -> &[UserId] {
        &self.0.owners
    }

    /// Every registered command, component and modal.
    pub fn routes(&self) -> Vec<RouteInfo> {
        self.0.routes.list()
    }

    /// Stops the bot. Running handlers get 10 seconds to finish.
    pub fn stop(&self) {
        self.0.stop.send_replace(true);
    }

    pub(crate) fn shared(&self) -> &Shared<S> {
        &self.0
    }

    pub(crate) fn cooldowns(&self) -> &Cooldowns {
        &self.0.cooldowns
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
}

/// A bot that was started with [`ClientBuilder::start`]. Dropping it stops everything at once.
pub struct Running<S> {
    client: Client<S>,
    shards: JoinSet<Result<(), GatewayError>>,
    dispatchers: JoinSet<()>,
    stop_hooks: Vec<Hook<S>>,
}

impl<S> Running<S> {
    /// A handle to the bot.
    pub fn client(&self) -> &Client<S> {
        &self.client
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
