use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::model::presence::UpdatePresence;
use crate::model::{ChannelId, GuildId, Param, UserId};

/// Something a bot tells the gateway.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[non_exhaustive]
pub enum GatewayCommand {
    /// Asks for members. Discord answers with `GUILD_MEMBERS_CHUNK` events.
    RequestMembers(RequestMembers),
    /// Asks for the soundboard sounds of guilds on this shard. Discord answers with `SOUNDBOARD_SOUNDS` events.
    RequestSoundboardSounds(Vec<GuildId>),
    /// Asks for the status texts and start times of voice channels. Discord answers with a `CHANNEL_INFO` event.
    RequestChannelInfo(GuildId),
    /// Joins, moves between or leaves voice channels.
    UpdateVoiceState(UpdateVoiceState),
    /// Changes the bot's status and activities.
    UpdatePresence(UpdatePresence),
}

impl GatewayCommand {
    pub(super) fn to_json(&self) -> String {
        match self {
            Self::RequestMembers(request) => json!({ "op": 8, "d": request }),
            Self::RequestSoundboardSounds(guilds) => json!({ "op": 31, "d": { "guild_ids": guilds } }),
            Self::RequestChannelInfo(guild) => {
                json!({ "op": 43, "d": { "guild_id": guild, "fields": ["status", "voice_start_time"] } })
            }
            Self::UpdateVoiceState(state) => json!({ "op": 4, "d": state }),
            Self::UpdatePresence(presence) => json!({ "op": 3, "d": presence }),
        }
        .to_string()
    }
}

/// Which members to send.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
#[must_use]
pub struct RequestMembers {
    /// The guild.
    pub guild_id: GuildId,
    /// Start of the username. Empty for everyone.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub query: Option<String>,
    /// Highest number of members, 0 for all.
    pub limit: u32,
    /// Whether to include presences. Needs the presence intent.
    pub presences: bool,
    /// Up to 100 users to look for instead of a name.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub user_ids: Vec<UserId>,
    /// Up to 32 bytes that are sent back with the answer.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nonce: Option<String>,
}

impl RequestMembers {
    fn new(guild_id: GuildId) -> Self {
        Self { guild_id, query: None, limit: 0, presences: false, user_ids: Vec::new(), nonce: None }
    }

    /// Every member. Needs the guild members intent.
    pub fn all(guild_id: GuildId) -> Self {
        Self { query: Some(String::new()), ..Self::new(guild_id) }
    }

    /// Up to 100 members whose username starts with a text.
    pub fn by_name(guild_id: GuildId, start: impl Param<String>, limit: u32) -> Self {
        Self { query: Some(start.param()), limit, ..Self::new(guild_id) }
    }

    /// Up to 100 members by ID.
    pub fn by_id(guild_id: GuildId, users: impl Param<Vec<UserId>>) -> Self {
        Self { user_ids: users.param(), ..Self::new(guild_id) }
    }

    /// Includes presences.
    pub fn presences(mut self) -> Self {
        self.presences = true;
        self
    }

    /// Sets text of up to 32 bytes that Discord sends back with the answer.
    pub fn nonce(mut self, nonce: impl Param<String>) -> Self {
        self.nonce = Some(nonce.param());
        self
    }
}

/// The bot's voice state in a guild.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
#[must_use]
pub struct UpdateVoiceState {
    /// The guild.
    pub guild_id: GuildId,
    /// Channel to be in. `None` leaves.
    pub channel_id: Option<ChannelId>,
    /// Whether the bot is muted.
    pub self_mute: bool,
    /// Whether the bot is deafened.
    pub self_deaf: bool,
}

impl UpdateVoiceState {
    /// Joins a channel or moves there.
    pub fn join(guild_id: GuildId, channel_id: ChannelId) -> Self {
        Self { guild_id, channel_id: Some(channel_id), self_mute: false, self_deaf: false }
    }

    /// Leaves voice.
    pub fn leave(guild_id: GuildId) -> Self {
        Self { guild_id, channel_id: None, self_mute: false, self_deaf: false }
    }

    /// Mutes the bot.
    pub fn muted(mut self) -> Self {
        self.self_mute = true;
        self
    }

    /// Deafens the bot.
    pub fn deafened(mut self) -> Self {
        self.self_deaf = true;
        self
    }
}
