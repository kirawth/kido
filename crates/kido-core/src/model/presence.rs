//! Presences and activities, received from and sent to the gateway.

use super::*;

string_enum! {
    /// Online status.
    pub enum Status {
        Online = "online",
        Idle = "idle",
        DoNotDisturb = "dnd",
        Invisible = "invisible",
        Offline = "offline",
    }
}

int_enum! {
    /// How an activity is worded.
    pub enum ActivityType {
        Playing = 0,
        Streaming = 1,
        Listening = 2,
        Watching = 3,
        Custom = 4,
        Competing = 5,
    }
}

int_enum! {
    /// Which field of an activity shows in the member list.
    pub enum StatusDisplay {
        Name = 0,
        State = 1,
        Details = 2,
    }
}

object! {
    /// Something a user is doing.
    pub struct Activity {
        pub name: String,
        #[serde(rename = "type")]
        pub kind: ActivityType,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub url: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub created_at: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub timestamps: Option<ActivityTimestamps>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub application_id: Option<ApplicationId>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub status_display_type: Option<StatusDisplay>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub details: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub details_url: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub state: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub state_url: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub emoji: Option<PartialEmoji>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub party: Option<ActivityParty>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub assets: Option<ActivityAssets>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub secrets: Option<ActivitySecrets>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub instance: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub flags: Option<ActivityFlags>,
        /// Button labels. Discord does not send the URLs.
        #[serde(skip_serializing_if = "Vec::is_empty")]
        pub buttons: Vec<String>,
    }
}

object! {
    /// When an activity started or ends, in Unix milliseconds.
    pub struct ActivityTimestamps {
        #[serde(skip_serializing_if = "Option::is_none")]
        pub start: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub end: Option<i64>,
    }
}

object! {
    /// The group a user plays in.
    pub struct ActivityParty {
        #[serde(skip_serializing_if = "Option::is_none")]
        pub id: Option<String>,
        /// Current and maximum size.
        #[serde(skip_serializing_if = "Option::is_none")]
        pub size: Option<[u32; 2]>,
    }
}

object! {
    /// Images of an activity.
    pub struct ActivityAssets {
        pub large_image: Option<String>,
        pub large_text: Option<String>,
        pub large_url: Option<String>,
        pub small_image: Option<String>,
        pub small_text: Option<String>,
        pub small_url: Option<String>,
        pub invite_cover_image: Option<String>,
    }
}

object! {
    /// Secrets for joining and spectating.
    pub struct ActivitySecrets {
        pub join: Option<String>,
        pub spectate: Option<String>,
        #[serde(rename = "match")]
        pub matches: Option<String>,
    }
}

impl Activity {
    fn named(kind: ActivityType, name: impl Param<String>) -> Self {
        Self { name: name.param(), kind, ..Default::default() }
    }

    /// "Playing {name}"
    pub fn playing(name: impl Param<String>) -> Self {
        Self::named(ActivityType::Playing, name)
    }

    /// "Listening to {name}"
    pub fn listening(name: impl Param<String>) -> Self {
        Self::named(ActivityType::Listening, name)
    }

    /// "Watching {name}"
    pub fn watching(name: impl Param<String>) -> Self {
        Self::named(ActivityType::Watching, name)
    }

    /// "Competing in {name}"
    pub fn competing(name: impl Param<String>) -> Self {
        Self::named(ActivityType::Competing, name)
    }

    /// "Streaming {name}" with a Twitch or YouTube URL.
    pub fn streaming(name: impl Param<String>, url: impl Param<String>) -> Self {
        Self { url: Some(url.param()), ..Self::named(ActivityType::Streaming, name) }
    }

    /// Plain status text.
    pub fn custom(text: impl Param<String>) -> Self {
        Self { state: Some(text.param()), ..Self::named(ActivityType::Custom, "Custom Status") }
    }
}

object! {
    /// The bot's own presence.
    pub struct UpdatePresence {
        /// Unix milliseconds since when the bot is idle.
        pub since: Option<i64>,
        pub activities: Vec<Activity>,
        pub status: Status,
        pub afk: bool,
    }
}

impl UpdatePresence {
    /// Online with one activity.
    pub fn new(activity: Activity) -> Self {
        Self { activities: vec![activity], ..Self::default() }
    }

    /// Changes the status.
    #[must_use]
    pub fn status(mut self, status: Status) -> Self {
        self.status = status;
        self
    }
}

object! {
    /// The user in a presence. Discord only guarantees the ID.
    pub struct PresenceUser {
        pub id: UserId,
    }
}

object! {
    /// Status per device. A missing entry means offline there.
    pub struct ClientStatus {
        pub desktop: Option<Status>,
        pub mobile: Option<Status>,
        pub web: Option<Status>,
        pub vr: Option<Status>,
    }
}

object! {
    /// A user's status and activities in a guild.
    pub struct Presence {
        pub user: PresenceUser,
        /// Missing inside `GUILD_CREATE`.
        pub guild_id: Option<GuildId>,
        pub status: Status,
        pub activities: Vec<Activity>,
        pub client_status: ClientStatus,
    }
}
