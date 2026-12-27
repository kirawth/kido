// Written by spec/generate.py. Edit spec/config.py instead of this file.

use super::*;

int_enum! {
/// Discord interaction type.
pub enum InteractionType {
    Ping = 1,
    ApplicationCommand = 2,
    MessageComponent = 3,
    ApplicationCommandAutocomplete = 4,
    ModalSubmit = 5,
    SocialLayerSkuPurchaseEligibility = 6,
}
}

int_enum! {
/// Discord interaction response type.
pub enum InteractionResponseType {
    Pong = 1,
    ChannelMessageWithSource = 4,
    DeferredChannelMessageWithSource = 5,
    DeferredUpdateMessage = 6,
    UpdateMessage = 7,
    ApplicationCommandAutocompleteResult = 8,
    Modal = 9,
    PremiumRequired = 10,
    LaunchActivity = 12,
    SocialLayerSkuPurchaseEligibility = 13,
}
}

int_enum! {
/// Discord interaction context.
pub enum InteractionContext {
    Guild = 0,
    BotDm = 1,
    PrivateChannel = 2,
}
}

int_enum! {
/// Discord ineligibility reason.
pub enum IneligibilityReason {
    Other = 0,
    OwnsSkuOrBundleComponent = 1,
    PlatformRestriction = 2,
}
}

int_enum! {
/// Discord installation kind.
pub enum InstallationKind {
    GuildInstall = 0,
    UserInstall = 1,
}
}

int_enum! {
/// Discord command type.
pub enum CommandType {
    Chat = 1,
    User = 2,
    Message = 3,
    PrimaryEntryPoint = 4,
}
}

int_enum! {
/// Discord command handler.
pub enum CommandHandler {
    AppHandler = 1,
    DiscordLaunchActivity = 2,
}
}

int_enum! {
/// Discord command option type.
pub enum CommandOptionType {
    SubCommand = 1,
    SubCommandGroup = 2,
    String = 3,
    Integer = 4,
    Boolean = 5,
    User = 6,
    Channel = 7,
    Role = 8,
    Mentionable = 9,
    Number = 10,
    Attachment = 11,
}
}

int_enum! {
/// Discord command permission type.
pub enum CommandPermissionType {
    Role = 1,
    User = 2,
    Channel = 3,
}
}

object! {
/// An application command, as registered with Discord.
pub struct ApplicationCommand {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<CommandId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub application_id: Option<ApplicationId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<AnyId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_member_permissions: Option<Permissions>,
    #[serde(rename = "type")]
    pub kind: CommandType,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name_localized: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name_localizations: Option<HashMap<Locale, String>>,
    pub description: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description_localized: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description_localizations: Option<HashMap<Locale, String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub guild_id: Option<GuildId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub contexts: Option<Vec<InteractionContext>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub integration_types: Vec<InstallationKind>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<CommandOption>,
    pub nsfw: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub handler: Option<CommandHandler>,
}
}

object! {
/// Discord command permissions object.
pub struct CommandPermissions {
    pub id: AnyId,
    pub application_id: ApplicationId,
    pub guild_id: GuildId,
    pub permissions: Vec<CommandPermission>,
}
}

object! {
/// Discord command permission object.
pub struct CommandPermission {
    pub id: AnyId,
    #[serde(rename = "type")]
    pub kind: CommandPermissionType,
    pub permission: bool,
}
}

object! {
/// Discord interaction callback response object.
pub struct InteractionCallbackResponse {
    pub interaction: InteractionCallback,
    pub resource: Option<InteractionCallbackResource>,
}
}

object! {
/// Discord interaction callback object.
pub struct InteractionCallback {
    pub id: InteractionId,
    #[serde(rename = "type")]
    pub kind: InteractionType,
    pub activity_instance_id: Option<String>,
    pub response_message_id: Option<MessageId>,
    pub response_message_loading: bool,
    pub response_message_ephemeral: bool,
    pub channel_id: Option<ChannelId>,
    pub guild_id: Option<GuildId>,
}
}

object! {
/// Discord interaction callback resource object.
pub struct InteractionCallbackResource {
    #[serde(rename = "type")]
    pub kind: InteractionResponseType,
    pub message: Option<Message>,
    pub activity_instance: Option<LaunchedActivity>,
}
}

object! {
/// Discord launched activity object.
pub struct LaunchedActivity {
    pub id: String,
}
}
