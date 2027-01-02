//! Message and modal components.
//!
//! The same types are used for building and for reading. Nesting reads like the finished message:
//!
//! ```
//! use kido_core::model::component::*;
//!
//! let layout = Container::new()
//!     .accent_color(0xFFD23F)
//!     .child(TextDisplay::new("## Ticket #42"))
//!     .child(Separator::new())
//!     .child(ActionRow::new([Button::danger("ticket:42:close", "Close")]));
//! assert_eq!(layout.components.len(), 3);
//! ```
//!
//! Limits and nesting are checked before a message is sent, see [`ValidationError`].
//!
//! [`ValidationError`]: super::ValidationError

use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;
use serde_json::value::RawValue;

use super::{AnyId, AttachmentId, ChannelType, ModalData, ModalValue, Param, PartialEmoji, RoleId, SkuId};

macro_rules! component {
    ($(#[$meta:meta])* pub struct $name:ident {
        required { $($(#[$req_meta:meta])* $req:ident: $req_ty:ty,)* }
        optional { $($(#[$opt_meta:meta])* $opt:ident $(= $opt_name:literal)?: $opt_ty:ty,)* }
    } $(, $(#[$child_meta:meta])* $child:ident: $child_ty:ty)?) => {
        $(#[$meta])*
        #[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
        #[serde(default)]
        #[non_exhaustive]
        #[must_use]
        pub struct $name {
            $($(#[$req_meta])* pub $req: $req_ty,)*
            $($(#[$opt_meta])* #[serde($(rename = $opt_name,)? skip_serializing_if = "Option::is_none")] pub $opt: Option<$opt_ty>,)*
            $($(#[$child_meta])* pub $child: $child_ty,)?
        }

        #[allow(clippy::new_without_default, reason = "Default is derived")]
        impl $name {
            #[doc = concat!("A `", stringify!($name), "` with its required fields set.")]
            pub fn new($($req: impl Param<$req_ty>),*) -> Self {
                Self { $($req: $req.param(),)* ..Self::default() }
            }

            $(
                $(#[$opt_meta])*
                pub fn $opt(mut self, value: impl Param<$opt_ty>) -> Self {
                    self.$opt = Some(value.param());
                    self
                }
            )*
        }
    };
}

int_enum! {
    /// Look of a button.
    pub enum ButtonStyle {
        Primary = 1,
        Secondary = 2,
        Success = 3,
        Danger = 4,
        Link = 5,
        Premium = 6,
    }
}

int_enum! {
    /// Look of an overflow menu item.
    pub enum MenuItemStyle {
        Default = 1,
        Danger = 2,
        Link = 3,
    }
}

int_enum! {
    /// Size of a text input.
    pub enum TextInputStyle {
        Short = 1,
        Paragraph = 2,
    }
}

int_enum! {
    /// Padding of a separator.
    pub enum Spacing {
        Small = 1,
        Large = 2,
    }
}

int_enum! {
    /// Size of a thumbnail.
    pub enum ThumbnailSize {
        LargeResponsive = 0,
        Large = 1,
        MediumResponsive = 2,
        Medium = 3,
        Small = 4,
    }
}

component! {
    /// A clickable button. Create it with [`Button::primary`] and its siblings.
    pub struct Button {
        required {}
        optional {
            /// Number that identifies the component in its message.
            id: u32,
            /// Look of the button.
            style: ButtonStyle,
            /// Text on the button, up to 80 characters.
            label: String,
            /// Emoji before the label.
            emoji: PartialEmoji,
            /// Identifier sent back when clicked, up to 100 characters.
            custom_id: String,
            /// What a premium button sells.
            sku_id: SkuId,
            /// Where a link button leads, up to 512 characters.
            url: String,
            /// Whether the button cannot be clicked.
            disabled: bool,
        }
    }
}

macro_rules! button_styles {
    ($($(#[$meta:meta])* $name:ident: $style:ident;)*) => {
        impl Button {
            $($(#[$meta])*
            pub fn $name(custom_id: impl Param<String>, label: impl Param<String>) -> Self {
                Self::new().style(ButtonStyle::$style).custom_id(custom_id).label(label)
            })*

            /// A button that opens a URL. Clicking it sends no interaction.
            pub fn link(url: impl Param<String>, label: impl Param<String>) -> Self {
                Self::new().style(ButtonStyle::Link).url(url).label(label)
            }

            /// A button that opens the purchase dialog of a SKU.
            pub fn premium(sku: SkuId) -> Self {
                Self::new().style(ButtonStyle::Premium).sku_id(sku)
            }
        }
    };
}

button_styles! {
    /// The main action.
    primary: Primary;
    /// A supporting action.
    secondary: Secondary;
    /// A positive action.
    success: Success;
    /// An action that cannot be undone.
    danger: Danger;
}

component! {
    /// One choice in a string select, radio group or checkbox group.
    pub struct SelectOption {
        required {
            /// Text the user sees, up to 100 characters.
            label: String,
            /// Text the bot receives, up to 100 characters.
            value: String,
        }
        optional {
            /// Text below the label, up to 100 characters.
            description: String,
            /// Emoji before the label. Only for string selects.
            emoji: PartialEmoji,
            /// Whether the choice starts selected.
            selected = "default": bool,
        }
    }
}

component! {
    /// A menu of fixed choices.
    pub struct StringSelect {
        required {
            /// Identifier sent back with the choice, up to 100 characters.
            custom_id: String,
            /// Up to 25 choices.
            options: Vec<SelectOption>,
        }
        optional {
            /// Number that identifies the component in its message.
            id: u32,
            /// Text shown while nothing is selected, up to 150 characters.
            placeholder: String,
            /// Fewest choices to pick, 1 by default.
            min_values: u32,
            /// Most choices to pick, 1 by default.
            max_values: u32,
            /// Whether a modal needs an answer here, `true` by default.
            required: bool,
            /// Whether the menu is locked. Not allowed in modals.
            disabled: bool,
        }
    }
}

string_enum! {
    /// What a preselected ID in a select menu refers to.
    pub enum DefaultValueKind {
        User = "user",
        Role = "role",
        Channel = "channel",
    }
}

/// A preselected entry in a user, role, mentionable or channel select.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DefaultValue {
    /// ID of the user, role or channel.
    pub id: AnyId,
    /// What the ID refers to.
    #[serde(rename = "type")]
    pub kind: DefaultValueKind,
}

macro_rules! entity_selects {
    ($($(#[$meta:meta])* $name:ident { $($(#[$extra_meta:meta])* $extra:ident: $extra_ty:ty,)* })*) => {$(
        component! {
            $(#[$meta])*
            pub struct $name {
                required {
                    /// Identifier sent back with the choice, up to 100 characters.
                    custom_id: String,
                }
                optional {
                    /// Number that identifies the component in its message.
                    id: u32,
                    /// Text shown while nothing is selected, up to 150 characters.
                    placeholder: String,
                    /// Entries that start selected.
                    default_values: Vec<DefaultValue>,
                    /// Fewest entries to pick, 1 by default.
                    min_values: u32,
                    /// Most entries to pick, 1 by default.
                    max_values: u32,
                    /// Whether a modal needs an answer here, `true` by default.
                    required: bool,
                    /// Whether the menu is locked. Not allowed in modals.
                    disabled: bool,
                    $($(#[$extra_meta])* $extra: $extra_ty,)*
                }
            }
        }
    )*};
}

entity_selects! {
    /// A menu of users.
    UserSelect {}
    /// A menu of roles.
    RoleSelect {}
    /// A menu of users and roles.
    MentionableSelect {}
    /// A menu of channels.
    ChannelSelect {
        /// Only offer channels of these types.
        channel_types: Vec<ChannelType>,
    }
}

component! {
    /// A text field in a modal.
    pub struct TextInput {
        required {
            /// Identifier sent back with the text, up to 100 characters.
            custom_id: String,
            /// One line or several.
            style: TextInputStyle,
        }
        optional {
            /// Number that identifies the component in its modal.
            id: u32,
            /// Label for inputs that sit in an action row. Inside a [`Label`], use the label's text.
            label: String,
            /// Fewest characters, up to 4000.
            min_length: u32,
            /// Most characters, up to 4000.
            max_length: u32,
            /// Whether an answer is needed, `true` by default.
            required: bool,
            /// Text already filled in.
            value: String,
            /// Text shown while empty, up to 100 characters.
            placeholder: String,
        }
    }
}

component! {
    /// Markdown text. A message holds up to 4000 characters across all of them.
    pub struct TextDisplay {
        required {
            /// The text.
            content: String,
        }
        optional {
            /// Number that identifies the component in its message.
            id: u32,
        }
    }
}

component! {
    /// An image or other media. Set `url` to a link or `attachment://name`; Discord fills in the rest.
    pub struct Media {
        required {
            /// Link or `attachment://name`.
            url: String,
        }
        optional {
            /// Link through Discord's proxy.
            proxy_url: String,
            /// Height in pixels.
            height: u32,
            /// Width in pixels.
            width: u32,
            /// ThumbHash preview.
            placeholder: String,
            /// Version of the preview.
            placeholder_version: u32,
            /// Media type.
            content_type: String,
            /// Bit 0 is set for animated images.
            flags: u32,
            /// Results of Discord's content scan.
            content_scan_metadata: ContentScan,
            /// ID of the uploaded attachment.
            attachment_id: AttachmentId,
        }
    }
}

/// Results of Discord's content scan: bit 0 explicit, bit 1 gore, bit 2 self-harm.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ContentScan {
    /// The raw bits.
    pub flags: u32,
}

impl Param<Media> for &str {
    fn param(self) -> Media {
        Media::new(self)
    }
}

impl Param<Media> for String {
    fn param(self) -> Media {
        Media::new(self)
    }
}

component! {
    /// A small image beside a section.
    pub struct Thumbnail {
        required {
            /// The image.
            media: Media,
        }
        optional {
            /// Number that identifies the component in its message.
            id: u32,
            /// Alt text, up to 1024 characters.
            description: String,
            /// Whether the image is blurred until clicked.
            spoiler: bool,
            /// Size, large by default.
            size: ThumbnailSize,
        }
    }
}

component! {
    /// One picture or video in a gallery.
    pub struct GalleryItem {
        required {
            /// The picture or video.
            media: Media,
        }
        optional {
            /// Alt text, up to 1024 characters.
            description: String,
            /// Whether the media is blurred until clicked.
            spoiler: bool,
        }
    }
}

component! {
    /// 1 to 10 pictures or videos in a grid.
    pub struct MediaGallery {
        required {
            /// The pictures and videos.
            items: Vec<GalleryItem>,
        }
        optional {
            /// Number that identifies the component in its message.
            id: u32,
        }
    }
}

component! {
    /// An uploaded file. The media has to be `attachment://name`.
    pub struct FileDisplay {
        required {
            /// The file.
            file: Media,
        }
        optional {
            /// Number that identifies the component in its message.
            id: u32,
            /// Whether the file is hidden until clicked.
            spoiler: bool,
            /// File name, filled in by Discord.
            name: String,
            /// Size in bytes, filled in by Discord.
            size: u32,
        }
    }
}

component! {
    /// Space between components, with a line by default.
    pub struct Separator {
        required {}
        optional {
            /// Number that identifies the component in its message.
            id: u32,
            /// Whether to draw a line, `true` by default.
            divider: bool,
            /// How much space, small by default.
            spacing: Spacing,
        }
    }
}

/// Up to 5 buttons and overflow menus, or one select menu.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct ActionRow {
    /// Number that identifies the component in its message.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<u32>,
    /// The buttons, overflow menus or select menu.
    pub components: Vec<AnyComponent>,
}

component! {
    /// A box around other components.
    pub struct Container {
        required {}
        optional {
            /// Number that identifies the component in its message.
            id: u32,
            /// Color of the bar on the side as `0xRRGGBB`.
            accent_color: u32,
            /// Whether the content is blurred until clicked.
            spoiler: bool,
        }
    },
    /// What the box contains.
    components: Vec<AnyComponent>
}

component! {
    /// 1 to 10 sections that expand when clicked.
    pub struct Collapsible {
        required {
            /// The sections.
            items: Vec<CollapsibleItem>,
        }
        optional {
            /// Number that identifies the component in its message.
            id: u32,
        }
    }
}

component! {
    /// One section of a [`Collapsible`].
    pub struct CollapsibleItem {
        required {
            /// Title, up to 100 characters.
            label: String,
        }
        optional {
            /// Text below the title, up to 100 characters.
            description: String,
            /// Whether it starts expanded.
            expanded: bool,
        }
    },
    /// What shows when expanded.
    components: Vec<AnyComponent>
}

component! {
    /// A button that opens a menu of further actions.
    pub struct OverflowMenu {
        required {
            /// 1 to 8 groups with at most 8 items in total.
            groups: Vec<MenuGroup>,
        }
        optional {
            /// Number that identifies the component in its message.
            id: u32,
        }
    }
}

component! {
    /// Items that belong together in an [`OverflowMenu`].
    pub struct MenuGroup {
        required {}
        optional {
            /// Heading, up to 80 characters.
            label: String,
        }
    },
    /// The [`MenuActionItem`]s.
    components: Vec<AnyComponent>
}

component! {
    /// An action in an [`OverflowMenu`].
    pub struct MenuActionItem {
        required {
            /// Text of the item, up to 80 characters.
            label: String,
        }
        optional {
            /// Number that identifies the component in its message.
            id: u32,
            /// Identifier sent back when clicked, up to 100 characters.
            custom_id: String,
            /// Look of the item.
            style: MenuItemStyle,
            /// Text below the label, up to 100 characters.
            description: String,
            /// Where a link item leads, up to 512 characters.
            url: String,
            /// Emoji before the label.
            emoji: PartialEmoji,
            /// Whether the item cannot be clicked.
            disabled: bool,
        }
    }
}

component! {
    /// Text and description around one modal input.
    pub struct Label {
        required {
            /// The label, up to 45 characters.
            label: String,
        }
        optional {
            /// Number that identifies the component in its modal.
            id: u32,
            /// Text below the label, up to 100 characters.
            description: String,
        }
    },
    /// The input.
    #[serde(skip_serializing_if = "Option::is_none")]
    component: Option<Box<AnyComponent>>
}

component! {
    /// A file picker in a modal.
    pub struct FileUpload {
        required {
            /// Identifier sent back with the files, up to 100 characters.
            custom_id: String,
        }
        optional {
            /// Number that identifies the component in its modal.
            id: u32,
            /// Fewest files, 1 by default.
            min_values: u32,
            /// Most files, 1 by default, up to 10.
            max_values: u32,
            /// Whether a file is needed, `true` by default.
            required: bool,
            /// `image`, `video`, `audio` or extensions such as `.pdf`, up to 10.
            file_types: Vec<String>,
        }
    }
}

component! {
    /// 2 to 10 options in a modal, of which one can be picked.
    pub struct RadioGroup {
        required {
            /// Identifier sent back with the choice, up to 100 characters.
            custom_id: String,
            /// The options.
            options: Vec<SelectOption>,
        }
        optional {
            /// Number that identifies the component in its modal.
            id: u32,
            /// Whether a choice is needed, `true` by default.
            required: bool,
        }
    }
}

component! {
    /// 1 to 10 checkboxes in a modal.
    pub struct CheckboxGroup {
        required {
            /// Identifier sent back with the choices, up to 100 characters.
            custom_id: String,
            /// The checkboxes.
            options: Vec<SelectOption>,
        }
        optional {
            /// Number that identifies the component in its modal.
            id: u32,
            /// Fewest boxes to check, 1 by default.
            min_values: u32,
            /// Most boxes to check, all by default.
            max_values: u32,
            /// Whether a choice is needed, `true` by default.
            required: bool,
        }
    }
}

component! {
    /// A single checkbox in a modal.
    pub struct Checkbox {
        required {
            /// Identifier sent back with the state, up to 100 characters.
            custom_id: String,
        }
        optional {
            /// Number that identifies the component in its modal.
            id: u32,
            /// Whether it starts checked.
            checked = "default": bool,
        }
    }
}

component! {
    /// A color picker in a modal.
    pub struct ColorPicker {
        required {
            /// Identifier sent back with the color, up to 100 characters.
            custom_id: String,
        }
        optional {
            /// Number that identifies the component in its modal.
            id: u32,
            /// Whether a color is needed, `true` by default.
            required: bool,
            /// Color that starts selected, as `0xRRGGBB`.
            color = "default": u32,
        }
    }
}

fn select_options(options: &mut [SelectOption], picked: &[String]) {
    for option in options {
        option.selected = Some(picked.contains(&option.value));
    }
}

impl AnyComponent {
    /// The custom ID of an input in a modal.
    fn input_id(&self) -> Option<&str> {
        Some(match self {
            Self::TextInput(input) => &input.custom_id,
            Self::Checkbox(input) => &input.custom_id,
            Self::ColorPicker(input) => &input.custom_id,
            Self::RadioGroup(input) => &input.custom_id,
            Self::CheckboxGroup(input) => &input.custom_id,
            Self::StringSelect(input) => &input.custom_id,
            Self::UserSelect(input) => &input.custom_id,
            Self::RoleSelect(input) => &input.custom_id,
            Self::ChannelSelect(input) => &input.custom_id,
            Self::MentionableSelect(input) => &input.custom_id,
            _ => return None,
        })
    }

    /// Puts back what somebody entered in this input of a modal.
    pub(super) fn fill(&mut self, entered: &ModalData) {
        let ids = |values: &[String], kind: &dyn Fn(AnyId) -> DefaultValueKind| {
            let ids = values.iter().filter_map(|value| value.parse().ok());
            Some(ids.map(|id| DefaultValue { id, kind: kind(id) }).collect::<Vec<_>>())
        };
        let Some(value) = self.input_id().and_then(|custom_id| entered.get(custom_id)) else { return };
        match (self, value) {
            (Self::TextInput(input), ModalValue::Text(text)) => input.value = Some(text.clone()),
            (Self::Checkbox(input), ModalValue::Checked(checked)) => input.checked = Some(*checked),
            (Self::ColorPicker(input), ModalValue::Color(color)) => input.color = *color,
            (Self::RadioGroup(input), ModalValue::Choice(picked)) => {
                select_options(&mut input.options, picked.as_slice());
            }
            (Self::CheckboxGroup(input), ModalValue::Choices(picked)) => select_options(&mut input.options, picked),
            (Self::StringSelect(input), ModalValue::Choices(picked)) => select_options(&mut input.options, picked),
            (Self::UserSelect(input), ModalValue::Choices(picked)) => {
                input.default_values = ids(picked, &|_| DefaultValueKind::User);
            }
            (Self::RoleSelect(input), ModalValue::Choices(picked)) => {
                input.default_values = ids(picked, &|_| DefaultValueKind::Role);
            }
            (Self::ChannelSelect(input), ModalValue::Choices(picked)) => {
                input.default_values = ids(picked, &|_| DefaultValueKind::Channel);
            }
            (Self::MentionableSelect(input), ModalValue::Choices(picked)) => {
                input.default_values = ids(picked, &|id| {
                    let is_role = entered.resolved.roles.contains_key(&RoleId::new(id.get()));
                    if is_role { DefaultValueKind::Role } else { DefaultValueKind::User }
                });
            }
            _ => {}
        }
    }
}

macro_rules! any_component {
    ($($variant:ident = $value:literal,)*) => {
        /// Any component, by type.
        #[derive(Clone, Debug, PartialEq)]
        #[non_exhaustive]
        pub enum AnyComponent {
            $(#[doc = concat!("See [`", stringify!($variant), "`].")] $variant($variant),)*
            /// A component added by Discord after this version of Kido, as raw JSON.
            Unknown(Value),
        }

        impl AnyComponent {
            /// Discord's number for the component type, 0 for unknown ones without a type.
            pub fn type_id(&self) -> u32 {
                match self {
                    $(Self::$variant(_) => $value,)*
                    Self::Unknown(raw) => raw.get("type").and_then(Value::as_u64).and_then(|kind| kind.try_into().ok()).unwrap_or(0),
                }
            }
        }

        $(impl From<$variant> for AnyComponent {
            fn from(component: $variant) -> Self {
                Self::$variant(component)
            }
        })*

        impl Serialize for AnyComponent {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                #[derive(Serialize)]
                struct Tagged<'a, T> {
                    #[serde(rename = "type")]
                    kind: u32,
                    #[serde(flatten)]
                    component: &'a T,
                }
                match self {
                    $(Self::$variant(component) => Tagged { kind: $value, component }.serialize(serializer),)*
                    Self::Unknown(raw) => raw.serialize(serializer),
                }
            }
        }

        impl<'de> Deserialize<'de> for AnyComponent {
            fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                #[derive(Deserialize)]
                struct Tag {
                    #[serde(default, rename = "type")]
                    kind: Option<u64>,
                }
                let raw = if deserializer.is_human_readable() {
                    Box::<RawValue>::deserialize(deserializer)?
                } else {
                    // A store of the cache with a format of its own, which cannot hand over a part as JSON.
                    serde_json::value::to_raw_value(&Value::deserialize(deserializer)?).map_err(D::Error::custom)?
                };
                let raw = raw.get();
                let component = match serde_json::from_str::<Tag>(raw).map_err(D::Error::custom)?.kind {
                    $(Some($value) => serde_json::from_str(raw).map(Self::$variant),)*
                    _ => serde_json::from_str(raw).map(Self::Unknown),
                };
                component.map_err(D::Error::custom)
            }
        }
    };
}

macro_rules! children {
    ($($name:ident),*) => {$(
        impl $name {
            /// Adds a component. Plain text becomes a [`TextDisplay`].
            pub fn child(mut self, component: impl Into<AnyComponent>) -> Self {
                self.components.push(component.into());
                self
            }

            /// Adds several components.
            pub fn children<T: Into<AnyComponent>>(mut self, components: impl IntoIterator<Item = T>) -> Self {
                self.components.extend(components.into_iter().map(Into::into));
                self
            }
        }
    )*};
}

children!(Container, CollapsibleItem, MenuGroup);

impl ActionRow {
    /// A row of buttons, or a single select menu.
    pub fn new<T: Into<AnyComponent>>(components: impl IntoIterator<Item = T>) -> Self {
        Self { id: None, components: components.into_iter().map(Into::into).collect() }
    }
}

/// 1 to 3 texts with a button, thumbnail or overflow menu beside them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Section {
    /// Number that identifies the component in its message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<u32>,
    /// The texts.
    #[serde(default)]
    pub components: Vec<AnyComponent>,
    /// The button, thumbnail or overflow menu.
    #[serde(default = "no_accessory")]
    pub accessory: Box<AnyComponent>,
}

/// Stands in when Discord leaves the accessory out.
fn no_accessory() -> Box<AnyComponent> {
    Box::new(AnyComponent::Unknown(Value::Null))
}

impl Section {
    /// Text with an accessory.
    pub fn new(text: impl Param<String>, accessory: impl Into<AnyComponent>) -> Self {
        Self { id: None, components: vec![TextDisplay::new(text).into()], accessory: Box::new(accessory.into()) }
    }

    /// Adds another text.
    #[must_use]
    pub fn text(mut self, text: impl Param<String>) -> Self {
        self.components.push(TextDisplay::new(text).into());
        self
    }
}

impl Label {
    /// A label around an input.
    pub fn around(label: impl Param<String>, input: impl Into<AnyComponent>) -> Self {
        Self { component: Some(Box::new(input.into())), ..Self::new(label) }
    }
}

any_component! {
    ActionRow = 1,
    Button = 2,
    StringSelect = 3,
    TextInput = 4,
    UserSelect = 5,
    RoleSelect = 6,
    MentionableSelect = 7,
    ChannelSelect = 8,
    Section = 9,
    TextDisplay = 10,
    Thumbnail = 11,
    MediaGallery = 12,
    FileDisplay = 13,
    Separator = 14,
    Container = 17,
    Label = 18,
    FileUpload = 19,
    RadioGroup = 21,
    CheckboxGroup = 22,
    Checkbox = 23,
    Collapsible = 24,
    OverflowMenu = 25,
    MenuActionItem = 26,
    ColorPicker = 28,
}

impl From<&str> for AnyComponent {
    fn from(text: &str) -> Self {
        TextDisplay::new(text).into()
    }
}

impl From<String> for AnyComponent {
    fn from(text: String) -> Self {
        TextDisplay::new(text).into()
    }
}

impl AnyComponent {
    /// Switches off every button, menu and menu item in it. Links still work.
    pub fn disable(&mut self) {
        match self {
            Self::Button(button) => match button.style {
                Some(ButtonStyle::Link | ButtonStyle::Premium) => {}
                _ => button.disabled = Some(true),
            },
            Self::StringSelect(menu) => menu.disabled = Some(true),
            Self::UserSelect(menu) => menu.disabled = Some(true),
            Self::RoleSelect(menu) => menu.disabled = Some(true),
            Self::MentionableSelect(menu) => menu.disabled = Some(true),
            Self::ChannelSelect(menu) => menu.disabled = Some(true),
            Self::MenuActionItem(item) if item.style != Some(MenuItemStyle::Link) => item.disabled = Some(true),
            Self::ActionRow(ActionRow { components, .. }) | Self::Container(Container { components, .. }) => {
                components.iter_mut().for_each(Self::disable);
            }
            Self::Section(section) => section.accessory.disable(),
            Self::Collapsible(collapsible) => {
                collapsible.items.iter_mut().flat_map(|item| &mut item.components).for_each(Self::disable);
            }
            Self::OverflowMenu(menu) => {
                menu.groups.iter_mut().flat_map(|group| &mut group.components).for_each(Self::disable);
            }
            _ => {}
        }
    }
}
