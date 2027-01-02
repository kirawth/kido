//! Remembers players over a restart of the bot.

use std::pin::Pin;
use std::time::Duration;

use kido_core::model::{GuildId, Timestamp};
use kido_core::storage::{Record, Storage};
use tokio::time::interval;

use crate::Lavalink;
use crate::node::Connection;
use crate::player::{Player, Saved};

type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

const TABLE: &str = "lavalink";
/// A change is written after at most this time.
const TICK: Duration = Duration::from_secs(1);
/// Every player is written once in this many ticks, because its position changes.
const ALL: u32 = 30;
/// Nobody expects older players to come back.
const OLDEST: Duration = Duration::from_secs(15 * 60);

/// What [`Lavalink`] needs of a [`Storage`]. Failures are logged, because music can go on without it.
pub(crate) trait Store: Send + Sync {
    /// Whether anything is remembered.
    fn is_on(&self) -> bool {
        true
    }
    fn load<'a>(&'a self, key: &'a str) -> BoxFuture<'a, Option<String>>;
    fn save<'a>(&'a self, key: &'a str, text: Option<String>) -> BoxFuture<'a, ()>;
    fn list(&self) -> BoxFuture<'_, Vec<(String, String)>>;
}

/// Remembers nothing.
pub(crate) struct Memory;

impl Store for Memory {
    fn is_on(&self) -> bool {
        false
    }

    fn load<'a>(&'a self, _: &'a str) -> BoxFuture<'a, Option<String>> {
        Box::pin(async { None })
    }

    fn save<'a>(&'a self, _: &'a str, _: Option<String>) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }

    fn list(&self) -> BoxFuture<'_, Vec<(String, String)>> {
        Box::pin(async { Vec::new() })
    }
}

impl<T: Storage> Store for T {
    fn load<'a>(&'a self, key: &'a str) -> BoxFuture<'a, Option<String>> {
        Box::pin(async move {
            match self.get(TABLE, key).await {
                Ok(record) => record.map(|record| record.text),
                Err(error) => {
                    tracing::warn!(
                        error = &*error as &dyn std::error::Error,
                        "cannot read what Lavalink has to remember"
                    );
                    None
                }
            }
        })
    }

    fn save<'a>(&'a self, key: &'a str, text: Option<String>) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let new = text.map(Record::new);
            let write = async {
                // Only this process writes the record, so this succeeds at once.
                loop {
                    let old = self.get(TABLE, key).await?;
                    if old == new || self.swap(TABLE, key, old.as_ref(), new.as_ref()).await? {
                        return Ok(());
                    }
                }
            };
            let result: kido_core::Result = write.await;
            if let Err(error) = result {
                tracing::warn!(error = &*error as &dyn std::error::Error, "cannot write what Lavalink has to remember");
            }
        })
    }

    fn list(&self) -> BoxFuture<'_, Vec<(String, String)>> {
        Box::pin(async move {
            match Storage::list(self, TABLE).await {
                Ok(records) => records.into_iter().map(|(key, record)| (key, record.text)).collect(),
                Err(error) => {
                    tracing::warn!(
                        error = &*error as &dyn std::error::Error,
                        "cannot read what Lavalink has to remember"
                    );
                    Vec::new()
                }
            }
        })
    }
}

fn player_key(guild: GuildId) -> String {
    format!("player:{guild}")
}

impl Lavalink {
    /// Whether a server should wait for the bot while it restarts. Several processes could not tell whose session is
    /// whose, so there, players begin again at the same place.
    fn keeps_sessions(&self) -> bool {
        self.0.store.is_on() && self.0.bot.get().is_some_and(|bot| !bot.has_peers)
    }

    pub(crate) async fn save_session(&self, node: &Connection, session: String) {
        if self.keeps_sessions() {
            self.0.store.save(&session_key(node), Some(session)).await;
        }
    }
}

fn session_key(node: &Connection) -> String {
    format!("session:{}", node.node.name)
}

/// Finds out which sessions the servers keep for this bot.
pub(crate) async fn restore_sessions(lavalink: &Lavalink) {
    if !lavalink.keeps_sessions() {
        return;
    }
    for node in &lavalink.0.nodes {
        if let Some(session) = lavalink.0.store.load(&session_key(node)).await {
            node.set_session(session);
        }
    }
}

/// Brings back the players of a shard that this process has just begun to run.
pub(crate) async fn restore_players(lavalink: &Lavalink, shard: u32) {
    let Some(bot) = lavalink.0.bot.get() else { return };
    for (key, text) in lavalink.0.store.list().await {
        let Some(guild) = key.strip_prefix("player:").and_then(|id| id.parse().ok()) else { continue };
        if bot.shards.of_guild(guild) != shard || lavalink.player(guild).is_some() {
            continue;
        }
        match serde_json::from_str::<Saved>(&text) {
            Ok(saved) if saved.at.as_millis() + OLDEST.as_millis() as i64 > Timestamp::now().as_millis() => {
                if let Some(player) = Player::restore(lavalink, guild, saved).filter(|player| player.server().is_up()) {
                    player.compare().await;
                }
            }
            _ => lavalink.0.store.save(&key, None).await,
        }
    }
}

/// Writes down what changes.
pub(crate) async fn keep(lavalink: Lavalink) -> kido_core::Result {
    let mut ticks = interval(TICK);
    let mut count = 0;
    loop {
        ticks.tick().await;
        count = (count + 1) % ALL;
        let gone = std::mem::take(&mut *crate::lock(&lavalink.0.gone));
        for guild in gone.into_iter().filter(|guild| lavalink.player(*guild).is_none()) {
            lavalink.0.store.save(&player_key(guild), None).await;
        }
        for player in lavalink.players() {
            if player.take_changed() || count == 0 {
                save(&lavalink, &player).await;
            }
        }
    }
}

async fn save(lavalink: &Lavalink, player: &Player) {
    lavalink.0.store.save(&player_key(player.guild()), serde_json::to_string(&player.saved()).ok()).await;
}

/// The last thing before the bot stops.
pub(crate) async fn finish(lavalink: &Lavalink) {
    if lavalink.0.store.is_on() {
        for player in lavalink.players() {
            save(lavalink, &player).await;
        }
    }
    if !lavalink.keeps_sessions() {
        for node in &lavalink.0.nodes {
            node.let_go(lavalink).await;
        }
    }
    // Players hold the whole, which holds them.
    crate::lock(&lavalink.0.players).clear();
}
