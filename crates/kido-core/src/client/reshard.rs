//! Changing the number of shards while the bot runs.

use std::time::Duration;

use super::Client;
use crate::gateway::ReshardError;
use crate::handler::State;

/// Discord lets no shard connect that would have more than 2,500.
const MOST_GUILDS: u64 = 2_000;
/// Guilds come slowly.
const LOOK: Duration = Duration::from_secs(60 * 60);

impl<S> Client<S> {
    /// Changes the number of shards while the bot runs. `None` for the number that Discord recommends.
    ///
    /// The new shards connect beside the old ones, which takes 5 seconds for each, or for each group of a large bot.
    /// Meanwhile everything goes on. Then they take over, and every event is handled once. This returns when they have.
    ///
    /// A voice call is connected again, so it is silent for a few seconds. Handlers of the event `Ready` are not called for
    /// the new shards, and functions from `observe_events` may miss an event or see one twice.
    ///
    /// It does not work in a [`cluster`](crate::cluster). Start processes with another number there.
    pub async fn reshard(&self, shards: impl Into<Option<u32>>) -> Result<(), ReshardError> {
        let gateway = self.http().get_gateway_bot().await?;
        let shards = shards.into().unwrap_or(gateway.shards);
        let left = gateway.session_start_limit.remaining;
        if shards == 0 {
            return Err(ReshardError::Zero);
        }
        if left < shards {
            return Err(ReshardError::Sessions { needed: shards, left });
        }
        self.shards().change_number(shards).await
    }
}

/// Adds shards when there are too many guilds for those that run.
pub(super) async fn follow_growth<S: State>(client: Client<S>) -> crate::Result {
    loop {
        client.clock().sleep_until(client.clock().now() + LOOK).await;
        let shards = client.shards().len();
        let guilds: u64 = client.shards().iter().map(|shard| u64::from(shard.guilds)).sum();
        if guilds <= MOST_GUILDS * u64::from(shards) {
            continue;
        }
        let gateway = client.http().get_gateway_bot().await?;
        if gateway.shards > shards
            && let Err(error) = client.reshard(gateway.shards).await
        {
            tracing::warn!(%error, "could not add shards, trying again in an hour");
        }
    }
}
