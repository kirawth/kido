// Written by spec/generate.py. Edit spec/config.py instead of this file.

use super::*;

string_enum! {
/// Discord external auth type.
pub enum ExternalAuthType {
    Oidc = "OIDC",
    EpicOnlineServicesAccessToken = "EPIC_ONLINE_SERVICES_ACCESS_TOKEN",
    EpicOnlineServicesIdToken = "EPIC_ONLINE_SERVICES_ID_TOKEN",
    SteamSessionTicket = "STEAM_SESSION_TICKET",
    UnityServicesIdToken = "UNITY_SERVICES_ID_TOKEN",
    DiscordBotIssuedAccessToken = "DISCORD_BOT_ISSUED_ACCESS_TOKEN",
    AppleIdToken = "APPLE_ID_TOKEN",
    PlaystationNetworkIdToken = "PLAYSTATION_NETWORK_ID_TOKEN",
}
}

object! {
/// A lobby of the Discord Social SDK.
pub struct Lobby {
    pub id: LobbyId,
    pub application_id: ApplicationId,
    pub metadata: Option<HashMap<String, String>>,
    pub members: Vec<LobbyMember>,
    pub linked_channel: Option<Box<Channel>>,
    pub flags: u32,
    pub override_event_webhooks_url: Option<String>,
}
}

object! {
/// Discord lobby member object.
pub struct LobbyMember {
    pub id: UserId,
    pub metadata: Option<HashMap<String, String>>,
    pub flags: LobbyMemberFlags,
    pub additional_name: Option<String>,
}
}

object! {
/// A message in a lobby.
pub struct LobbyMessage {
    pub id: MessageId,
    #[serde(rename = "type")]
    pub kind: MessageType,
    pub content: String,
    pub lobby_id: LobbyId,
    pub channel_id: ChannelId,
    pub author: User,
    pub lobby_member: Option<MessageLobbyMember>,
    pub metadata: HashMap<String, String>,
    pub moderation_metadata: HashMap<String, String>,
    pub flags: MessageFlags,
    pub application_id: Option<ApplicationId>,
    /// When it was sent. Only set on webhook events.
    pub timestamp: Option<Timestamp>,
    /// When it was last edited. Only set on webhook events.
    pub edited_timestamp: Option<Timestamp>,
}
}

object! {
/// An invite to the channel that is linked to a lobby.
pub struct LobbyInvite {
    pub code: String,
}
}

object! {
/// Tokens of a provisional account.
pub struct ProvisionalToken {
    pub token_type: String,
    pub access_token: Secret,
    pub expires_in: u32,
    pub scope: String,
    pub id_token: Secret,
    pub refresh_token: Option<Secret>,
    pub scopes: Option<Vec<String>>,
    pub expires_at_s: Option<i64>,
}
}
