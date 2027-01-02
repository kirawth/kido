use std::collections::HashMap;

use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;
use serde_json::value::RawValue;

use super::component::AnyComponent;
use super::*;

/// A user ran a command, clicked a component, or submitted a modal.
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
#[allow(missing_docs, reason = "fields have the names and meaning Discord documents")]
pub struct Interaction {
    pub id: InteractionId,
    pub application_id: ApplicationId,
    pub kind: InteractionType,
    /// Payload that depends on the type.
    pub data: InteractionData,
    pub guild_id: Option<GuildId>,
    pub channel: Option<Channel>,
    pub channel_id: Option<ChannelId>,
    /// Set in guilds, where it includes the user.
    pub member: Option<Member>,
    /// Set in DMs. [`Interaction::user`] works in both.
    pub direct_user: Option<User>,
    pub token: InteractionToken,
    pub message: Option<Box<Message>>,
    pub app_permissions: Permissions,
    pub locale: Option<Locale>,
    pub guild_locale: Option<Locale>,
    pub entitlements: Vec<Entitlement>,
    pub authorizing_integration_owners: HashMap<InstallationKind, AnyId>,
    pub context: Option<InteractionContext>,
    pub attachment_size_limit: u64,
}

/// Secret that lets the bot answer an interaction for 15 minutes. Not shown in debug output.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct InteractionToken(Box<str>);

impl InteractionToken {
    /// The secret itself. Never log it.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl From<&str> for InteractionToken {
    fn from(token: &str) -> Self {
        Self(token.into())
    }
}

impl std::fmt::Debug for InteractionToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("InteractionToken(..)")
    }
}

/// Payload of an [`Interaction`].
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub enum InteractionData {
    /// A ping, which has no payload.
    #[default]
    Ping,
    /// A command was run.
    Command(Box<CommandData>),
    /// A user is typing in an option with autocomplete.
    Autocomplete(Box<CommandData>),
    /// A button was clicked or a select menu used.
    Component(Box<ComponentData>),
    /// A modal was submitted.
    Modal(Box<ModalData>),
    /// Discord asks whether a user may buy an SKU of the Social SDK. The answer is
    /// [`InteractionResponse::PurchaseEligibility`]. Discord does not document the data, so this is JSON.
    PurchaseEligibility(Value),
    /// A type added by Discord after this version of Kido, as raw JSON.
    Unknown(Value),
}

object! {
    /// A command as the user ran it.
    pub struct CommandData {
        pub id: CommandId,
        pub name: String,
        #[serde(rename = "type")]
        pub kind: CommandType,
        pub resolved: ResolvedData,
        pub options: Vec<CommandDataOption>,
        pub guild_id: Option<GuildId>,
        pub target_id: Option<AnyId>,
    }
}

object! {
    /// An option as the user filled it in, or the subcommand they chose.
    pub struct CommandDataOption {
        pub name: String,
        #[serde(rename = "type")]
        pub kind: CommandOptionType,
        pub value: Option<Value>,
        pub options: Vec<CommandDataOption>,
        /// Whether the user is typing in this option right now.
        pub focused: bool,
    }
}

object! {
    /// A clicked button or used select menu.
    pub struct ComponentData {
        pub custom_id: String,
        pub component_type: u32,
        pub values: Vec<String>,
        pub resolved: ResolvedData,
    }
}

/// A submitted modal.
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct ModalData {
    /// The modal's identifier.
    pub custom_id: String,
    /// Every input, without the labels and rows around them.
    pub fields: Vec<ModalField>,
    /// Users, roles, channels and attachments that were picked.
    pub resolved: ResolvedData,
}

/// One submitted input.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct ModalField {
    /// The input's identifier.
    pub custom_id: String,
    /// What the user entered.
    pub value: ModalValue,
}

/// What a user entered in a modal input.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum ModalValue {
    /// Text input.
    Text(String),
    /// Radio group. `None` if nothing was picked.
    Choice(Option<String>),
    /// Checkbox group, select menu or file upload. IDs are written as text.
    Choices(Vec<String>),
    /// Checkbox.
    Checked(bool),
    /// Color picker, as `0xRRGGBB`. `None` if nothing was picked.
    Color(Option<u32>),
    /// An input added by Discord after this version of Kido, as raw JSON.
    Unknown(Value),
}

impl ModalData {
    /// The input with this custom ID.
    pub fn get(&self, custom_id: &str) -> Option<&ModalValue> {
        self.fields.iter().find(|field| field.custom_id == custom_id).map(|field| &field.value)
    }
}

impl<'de> Deserialize<'de> for ModalData {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct Raw {
            custom_id: String,
            #[serde(default)]
            components: Vec<Value>,
            #[serde(default)]
            resolved: ResolvedData,
        }

        fn collect(raw: Value, fields: &mut Vec<ModalField>) -> Result<(), serde_json::Error> {
            let Value::Object(mut raw) = raw else {
                return Ok(());
            };
            let kind = raw.get("type").and_then(Value::as_u64);
            match (kind, raw.remove("components"), raw.remove("component")) {
                (_, Some(Value::Array(children)), _) => {
                    return children.into_iter().try_for_each(|child| collect(child, fields));
                }
                (_, _, Some(child)) => return collect(child, fields),
                _ => {}
            }
            let Some(Value::String(custom_id)) = raw.remove("custom_id") else {
                return Ok(());
            };
            let mut take = |key| raw.remove(key).unwrap_or(Value::Null);
            let value = match kind {
                Some(4) => ModalValue::Text(Option::deserialize(take("value"))?.unwrap_or_default()),
                Some(3 | 5..=8 | 19 | 22) => {
                    ModalValue::Choices(Option::deserialize(take("values"))?.unwrap_or_default())
                }
                Some(21) => ModalValue::Choice(Option::deserialize(take("value"))?),
                Some(23) => ModalValue::Checked(Option::deserialize(take("value"))?.unwrap_or_default()),
                Some(28) => ModalValue::Color(Option::deserialize(take("value"))?),
                _ => ModalValue::Unknown(Value::Object(raw)),
            };
            fields.push(ModalField { custom_id, value });
            Ok(())
        }

        let raw = Raw::deserialize(deserializer)?;
        let mut fields = Vec::with_capacity(raw.components.len());
        raw.components
            .into_iter()
            .try_for_each(|component| collect(component, &mut fields))
            .map_err(D::Error::custom)?;
        Ok(Self { custom_id: raw.custom_id, fields, resolved: raw.resolved })
    }
}

impl<'de> Deserialize<'de> for Interaction {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Default, Deserialize)]
        #[serde(default)]
        struct Raw {
            id: InteractionId,
            application_id: ApplicationId,
            #[serde(rename = "type")]
            kind: InteractionType,
            data: Option<Box<RawValue>>,
            guild_id: Option<GuildId>,
            channel: Option<Channel>,
            channel_id: Option<ChannelId>,
            member: Option<Member>,
            user: Option<User>,
            token: InteractionToken,
            message: Option<Box<Message>>,
            app_permissions: Permissions,
            locale: Option<Locale>,
            guild_locale: Option<Locale>,
            entitlements: Vec<Entitlement>,
            authorizing_integration_owners: HashMap<InstallationKind, AnyId>,
            context: Option<InteractionContext>,
            attachment_size_limit: u64,
        }

        fn read<T: serde::de::DeserializeOwned, E: serde::de::Error>(data: Option<&RawValue>) -> Result<T, E> {
            serde_json::from_str(data.map_or("null", RawValue::get)).map_err(E::custom)
        }

        let raw = Raw::deserialize(deserializer)?;
        let data = raw.data.as_deref();
        let mut interaction = Self {
            data: match raw.kind {
                InteractionType::Ping => InteractionData::Ping,
                InteractionType::ApplicationCommand => InteractionData::Command(read(data)?),
                InteractionType::ApplicationCommandAutocomplete => InteractionData::Autocomplete(read(data)?),
                InteractionType::MessageComponent => InteractionData::Component(read(data)?),
                InteractionType::ModalSubmit => InteractionData::Modal(read(data)?),
                InteractionType::SocialLayerSkuPurchaseEligibility => InteractionData::PurchaseEligibility(read(data)?),
                _ => InteractionData::Unknown(read(data)?),
            },
            id: raw.id,
            application_id: raw.application_id,
            kind: raw.kind,
            guild_id: raw.guild_id,
            channel: raw.channel,
            channel_id: raw.channel_id,
            member: raw.member,
            direct_user: raw.user,
            token: raw.token,
            message: raw.message,
            app_permissions: raw.app_permissions,
            locale: raw.locale,
            guild_locale: raw.guild_locale,
            entitlements: raw.entitlements,
            authorizing_integration_owners: raw.authorizing_integration_owners,
            context: raw.context,
            attachment_size_limit: raw.attachment_size_limit,
        };
        // Discord only says once which guild all of this is from.
        let members = match &mut interaction.data {
            InteractionData::Command(data) | InteractionData::Autocomplete(data) => Some(&mut data.resolved.members),
            InteractionData::Component(data) => Some(&mut data.resolved.members),
            InteractionData::Modal(data) => Some(&mut data.resolved.members),
            _ => None,
        };
        for member in members.into_iter().flat_map(HashMap::values_mut).chain(&mut interaction.member) {
            member.guild_id = interaction.guild_id;
        }
        Ok(interaction)
    }
}

impl Interaction {
    /// Who caused the interaction, in guilds and in DMs. Missing only on pings.
    pub fn user(&self) -> Option<&User> {
        self.member.as_ref().and_then(|member| member.user.as_deref()).or(self.direct_user.as_ref())
    }
}

/// A form shown in a dialog.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct ModalForm {
    /// Identifier sent back on submit, up to 100 characters.
    pub custom_id: String,
    /// Title, up to 45 characters.
    pub title: String,
    /// Up to 5 labels and texts.
    pub components: Vec<AnyComponent>,
}

impl ModalForm {
    /// An empty form.
    pub fn new(custom_id: impl Param<String>, title: impl Param<String>) -> Self {
        Self { custom_id: custom_id.param(), title: title.param(), components: Vec::new() }
    }

    /// Adds a [`Label`](super::component::Label) or text.
    #[must_use]
    pub fn child(mut self, component: impl Into<AnyComponent>) -> Self {
        self.components.push(component.into());
        self
    }

    /// Fills in a text input before the form opens. Does nothing if there is no text input with this
    /// custom ID, which is the name of the field for forms from `#[derive(Modal)]`.
    #[must_use]
    pub fn prefill(mut self, input: &str, text: impl Param<String>) -> Self {
        let inputs = self.components.iter_mut().filter_map(|component| match component {
            AnyComponent::Label(label) => label.component.as_deref_mut(),
            _ => None,
        });
        for component in inputs {
            if let AnyComponent::TextInput(field) = component
                && field.custom_id == input
            {
                field.value = Some(text.param());
                break;
            }
        }
        self
    }

    /// Fills in what somebody entered before, so that they only have to correct what was wrong. Inputs are found by
    /// their custom IDs. Uploaded files are not kept, because Discord does not allow it.
    ///
    /// [`ModalContext::try_again`](crate::context::Context::try_again) does this on its own.
    #[must_use]
    pub fn fill(mut self, entered: &ModalData) -> Self {
        for component in &mut self.components {
            if let AnyComponent::Label(label) = component
                && let Some(input) = label.component.as_deref_mut()
            {
                input.fill(entered);
            }
        }
        self
    }
}

/// The first answer to an interaction.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum InteractionResponse {
    /// Sends a message.
    Message(Box<CreateMessage>),
    /// Shows "thinking" until the answer is edited.
    DeferMessage {
        /// Whether only the user sees it.
        ephemeral: bool,
    },
    /// Acknowledges a component without showing anything.
    DeferUpdate,
    /// Edits the message the component sits on.
    Update(Box<EditMessage>),
    /// Suggests up to 25 choices.
    Autocomplete(Vec<CommandChoice>),
    /// Opens a form. Not possible in answer to a modal.
    Modal(ModalForm),
    /// Launches the app's Activity.
    LaunchActivity,
    /// Says whether a user may buy an SKU of the Social SDK.
    PurchaseEligibility(PurchaseEligibility),
}

/// Whether a user may buy an SKU of the Social SDK.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[non_exhaustive]
pub struct PurchaseEligibility {
    /// Whether they may.
    pub eligible: bool,
    /// Why not.
    #[serde(rename = "ineligible_reason", skip_serializing_if = "Option::is_none")]
    pub reason: Option<IneligibilityReason>,
    /// Why not, in up to 255 characters.
    #[serde(rename = "ineligible_reason_description", skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

impl PurchaseEligibility {
    /// The user may buy it.
    pub fn allow() -> Self {
        Self { eligible: true, ..Self::default() }
    }

    /// The user may not buy it.
    pub fn deny(reason: IneligibilityReason, description: impl Param<String>) -> Self {
        Self { eligible: false, reason: Some(reason), description: Some(description.param()) }
    }
}

impl Serialize for InteractionResponse {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        struct Body<T> {
            #[serde(rename = "type")]
            kind: InteractionResponseType,
            #[serde(skip_serializing_if = "Option::is_none")]
            data: Option<T>,
        }
        #[derive(Serialize)]
        struct Flags {
            flags: MessageFlags,
        }
        #[derive(Serialize)]
        struct Choices<'a> {
            choices: &'a [CommandChoice],
        }

        use InteractionResponseType as Type;
        let plain = |kind| Body::<()> { kind, data: None };
        match self {
            Self::DeferUpdate => plain(Type::DeferredUpdateMessage).serialize(serializer),
            Self::LaunchActivity => plain(Type::LaunchActivity).serialize(serializer),
            Self::DeferMessage { ephemeral } => {
                let data = ephemeral.then_some(Flags { flags: MessageFlags::EPHEMERAL });
                Body { kind: Type::DeferredChannelMessageWithSource, data }.serialize(serializer)
            }
            Self::Message(message) => {
                Body { kind: Type::ChannelMessageWithSource, data: Some(message) }.serialize(serializer)
            }
            Self::Update(message) => Body { kind: Type::UpdateMessage, data: Some(message) }.serialize(serializer),
            Self::Autocomplete(choices) => {
                Body { kind: Type::ApplicationCommandAutocompleteResult, data: Some(Choices { choices }) }
                    .serialize(serializer)
            }
            Self::Modal(form) => Body { kind: Type::Modal, data: Some(form) }.serialize(serializer),
            Self::PurchaseEligibility(answer) => {
                Body { kind: Type::SocialLayerSkuPurchaseEligibility, data: Some(answer) }.serialize(serializer)
            }
        }
    }
}
