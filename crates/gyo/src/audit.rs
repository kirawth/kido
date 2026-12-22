use std::time::Duration;

use kido::model::{ChannelId, GuildId, UserId};

/// What happened in the console, for [`GyoBuilder::audit`](crate::GyoBuilder::audit).
///
/// It never has the code itself, which can contain secrets.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct AuditEntry {
    /// What was done, such as `run`, `edit`, `delete` or `denied`.
    pub action: &'static str,
    /// Who did it.
    pub user: UserId,
    /// The channel.
    pub channel: Option<ChannelId>,
    /// The guild. `None` in direct messages.
    pub guild: Option<GuildId>,
    /// ID of the reply with its controls, the same for everything done with it.
    pub session: Option<String>,
    /// Name of the mode.
    pub mode: Option<String>,
    /// How it ended.
    pub outcome: Outcome,
    /// Length of the input in bytes.
    pub input_length: usize,
    /// How long it ran.
    pub duration: Option<Duration>,
}

/// How something ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Outcome {
    /// It worked.
    Ok,
    /// It failed.
    Failed,
    /// The user is no owner, or it belongs to another one.
    Denied,
    /// An owner stopped it.
    Stopped,
    /// It took too long.
    TimedOut,
    /// It waits for a confirmation, or was not confirmed.
    Unconfirmed,
}

impl AuditEntry {
    pub(crate) fn new(action: &'static str, user: UserId) -> Self {
        Self {
            action,
            user,
            channel: None,
            guild: None,
            session: None,
            mode: None,
            outcome: Outcome::Ok,
            input_length: 0,
            duration: None,
        }
    }
}
