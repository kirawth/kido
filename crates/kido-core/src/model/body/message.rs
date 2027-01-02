use std::io;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;

use bytes::Bytes;
use serde::{Serialize, Serializer};
use tokio::io::AsyncRead;

use super::validate::{ValidationError, validate_message};
use super::*;
use crate::BoxFuture;
use crate::model::component::AnyComponent;

/// A file to upload.
#[derive(Clone, PartialEq, Eq)]
pub struct File {
    pub(crate) name: String,
    pub(crate) source: Source,
    pub(crate) description: Option<String>,
}

/// Something that is read while it is sent.
pub(crate) type Reader = Pin<Box<dyn AsyncRead + Send>>;

/// Where the content of a file comes from.
#[derive(Clone, PartialEq, Eq)]
pub(crate) enum Source {
    Bytes(Bytes),
    Open(Open),
}

/// Opens something to read. A request that has to be repeated opens it again.
#[derive(Clone)]
pub(crate) struct Open {
    pub size: Option<u64>,
    pub open: Arc<dyn Fn() -> BoxFuture<'static, io::Result<Reader>> + Send + Sync>,
}

impl PartialEq for Open {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.open, &other.open)
    }
}

impl Eq for Open {}

impl Source {
    /// The number of bytes, if it is known.
    pub fn size(&self) -> Option<u64> {
        match self {
            Self::Bytes(bytes) => Some(bytes.len() as u64),
            Self::Open(Open { size, .. }) => *size,
        }
    }
}

impl File {
    /// A file with a name and content.
    pub fn new(name: impl Into<String>, bytes: impl Into<Bytes>) -> Self {
        Self { name: name.into(), source: Source::Bytes(bytes.into()), description: None }
    }

    /// A file from the disk, with its name. It is read piece by piece while it is sent, so a large one needs no memory.
    ///
    /// The path must not come from a user, who could otherwise read any file.
    pub async fn open(path: impl Into<PathBuf>) -> io::Result<Self> {
        let path = path.into();
        let size = tokio::fs::metadata(&path).await?.len();
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        Ok(Self::stream(name, Some(size), move || tokio::fs::File::open(path.clone())))
    }

    /// Anything that can be read, such as a download. It is read piece by piece while it is sent.
    ///
    /// Kido calls `open` for each attempt, and mostly there is only one. If you know the size in bytes, say it. It has
    /// to be right.
    pub fn stream<R, Fut>(
        name: impl Into<String>,
        size: Option<u64>,
        open: impl Fn() -> Fut + Send + Sync + 'static,
    ) -> Self
    where
        R: AsyncRead + Send + 'static,
        Fut: Future<Output = io::Result<R>> + Send + 'static,
    {
        let open = move || {
            let opening = open();
            Box::pin(async move { Ok(Box::pin(opening.await?) as Reader) }) as BoxFuture<'static, _>
        };
        Self { name: name.into(), source: Source::Open(Open { size, open: Arc::new(open) }), description: None }
    }

    /// Gives it another name.
    pub fn name(mut self, name: impl Into<String>) -> Self {
        self.name = name.into();
        self
    }

    /// Adds alt text.
    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }
}

impl std::fmt::Debug for File {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.source.size() {
            Some(size) => write!(f, "File({:?}, {size} bytes)", self.name),
            None => write!(f, "File({:?})", self.name),
        }
    }
}

/// A body that can carry files and is checked before it is sent.
pub trait MessageBody: Serialize {
    /// Fills in derived fields and checks Discord's limits.
    fn prepare(&mut self) -> Result<(), ValidationError>;
    /// Takes the files out of the body.
    fn take_files(&mut self) -> Vec<File>;
    /// Sets who may be notified, if the message does not say.
    fn default_mentions(&mut self, mentions: &AllowedMentions) {
        let _ = mentions;
    }
    /// Makes sure that Discord does not do it again if it gets the request twice, if that is possible.
    fn only_once(&mut self) -> bool {
        false
    }
}

/// Which mentions in a message notify someone.
///
/// An empty value, [`AllowedMentions::none`], notifies nobody. A message that does not say anything uses what
/// [`ClientBuilder::allowed_mentions`](crate::client::ClientBuilder::allowed_mentions) was set to, which is
/// [`AllowedMentions::direct`] at first.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[non_exhaustive]
pub struct AllowedMentions {
    /// Kinds of mentions that always notify.
    pub parse: Vec<MentionKind>,
    /// Users that may be notified.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub users: Vec<UserId>,
    /// Roles that may be notified.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub roles: Vec<RoleId>,
    /// Whether a reply notifies the author of the original message.
    pub replied_user: bool,
}

impl AllowedMentions {
    /// Notifies nobody.
    pub fn none() -> Self {
        Self::default()
    }

    /// Notifies users, roles and the author of the message that is replied to, but not `@everyone` and `@here`.
    pub fn direct() -> Self {
        Self { parse: vec![MentionKind::Users, MentionKind::Roles], replied_user: true, ..Self::default() }
    }

    /// Notifies everyone who is mentioned, also with `@everyone` and `@here`.
    pub fn all() -> Self {
        let parse = vec![MentionKind::Everyone, MentionKind::Users, MentionKind::Roles];
        Self { parse, replied_user: true, ..Self::default() }
    }

    /// Notifies only these users.
    pub fn users(users: impl IntoIterator<Item = UserId>) -> Self {
        Self { users: users.into_iter().collect(), ..Self::default() }
    }
}

/// Describes an attachment in a request.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct AttachmentEntry {
    id: AttachmentId,
    #[serde(skip_serializing_if = "Option::is_none")]
    filename: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<String>,
}

fn entries(files: &[File]) -> impl Iterator<Item = AttachmentEntry> + '_ {
    (0..).zip(files).map(|(index, file)| AttachmentEntry {
        id: AttachmentId::new(index),
        filename: Some(file.name.clone()),
        description: file.description.clone(),
    })
}

/// A poll to send with a message.
///
/// ```
/// use kido_core::model::body::CreatePoll;
///
/// let poll = CreatePoll::new("Which color?").answer("Yellow").answer("Violet").hours(48);
/// ```
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[non_exhaustive]
#[must_use]
pub struct CreatePoll {
    /// The question.
    pub question: PollMedia,
    /// 1 to 10 answers.
    pub answers: Vec<CreatePollAnswer>,
    /// How long the poll runs, 24 hours by default, up to 768.
    #[serde(rename = "duration", skip_serializing_if = "Option::is_none")]
    pub hours: Option<u32>,
    /// Whether several answers can be picked.
    pub allow_multiselect: bool,
}

/// An answer in a [`CreatePoll`].
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct CreatePollAnswer {
    /// Text and emoji of the answer.
    pub poll_media: PollMedia,
}

impl CreatePoll {
    /// A poll with a question of up to 300 characters.
    pub fn new(question: impl Param<String>) -> Self {
        Self { question: PollMedia { text: Some(question.param()), emoji: None }, ..Self::default() }
    }

    /// Adds an answer of up to 55 characters.
    pub fn answer(self, text: impl Param<String>) -> Self {
        self.push(text.param(), None)
    }

    /// Adds an answer with an emoji.
    pub fn emoji_answer(self, emoji: impl Param<PartialEmoji>, text: impl Param<String>) -> Self {
        self.push(text.param(), Some(emoji.param()))
    }

    fn push(mut self, text: String, emoji: Option<PartialEmoji>) -> Self {
        self.answers.push(CreatePollAnswer { poll_media: PollMedia { text: Some(text), emoji } });
        self
    }

    /// Sets how many hours the poll runs.
    pub fn hours(mut self, hours: u32) -> Self {
        self.hours = Some(hours);
        self
    }

    /// Lets people pick several answers.
    pub fn multiselect(mut self) -> Self {
        self.allow_multiselect = true;
        self
    }
}

fn is_empty_flags(flags: &MessageFlags) -> bool {
    flags.is_empty()
}

/// A message to send. Text, embeds and components convert into it.
///
/// ```
/// use kido_core::model::{CreateMessage, Embed};
///
/// let message = CreateMessage::new().content("Done").embed(Embed::new().title("Result")).ephemeral();
/// let short: CreateMessage = "Done".into();
/// ```
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[non_exhaustive]
#[must_use]
pub struct CreateMessage {
    /// Text, up to 2000 characters.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
    /// Up to 10 embeds.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub embeds: Vec<Embed>,
    /// Buttons, menus and layout components.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub components: Vec<AnyComponent>,
    /// Who gets notified. Discord notifies everyone mentioned by default.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allowed_mentions: Option<AllowedMentions>,
    /// Message this one replies to or forwards.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message_reference: Option<MessageReference>,
    /// Up to 3 stickers.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sticker_ids: Vec<StickerId>,
    /// A poll.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub poll: Option<CreatePoll>,
    /// Flags such as ephemeral and silent.
    #[serde(skip_serializing_if = "is_empty_flags")]
    pub flags: MessageFlags,
    /// Whether the message is read aloud.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub tts: bool,
    /// Text of up to 25 characters that identifies the request.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nonce: Option<String>,
    /// Whether Discord drops a second message with the same nonce.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub enforce_nonce: bool,
    /// A client theme to share.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shared_client_theme: Option<ClientTheme>,
    /// Files to upload.
    #[serde(skip)]
    pub files: Vec<File>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    attachments: Vec<AttachmentEntry>,
}

impl CreateMessage {
    /// An empty message.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the text.
    pub fn content(mut self, content: impl Param<String>) -> Self {
        self.content = Some(content.param());
        self
    }

    /// Adds an embed.
    pub fn embed(mut self, embed: Embed) -> Self {
        self.embeds.push(embed);
        self
    }

    /// Adds a component. Layout components such as containers cannot be mixed with text and embeds.
    pub fn component(mut self, component: impl Into<AnyComponent>) -> Self {
        self.components.push(component.into());
        self
    }

    /// Adds a file.
    pub fn file(mut self, file: File) -> Self {
        self.files.push(file);
        self
    }

    /// Adds a poll.
    pub fn poll(mut self, poll: CreatePoll) -> Self {
        self.poll = Some(poll);
        self
    }

    /// Adds a sticker.
    pub fn sticker(mut self, sticker: StickerId) -> Self {
        self.sticker_ids.push(sticker);
        self
    }

    /// Shows the message only to the user. Works only in answers to interactions.
    pub fn ephemeral(self) -> Self {
        self.flags(MessageFlags::EPHEMERAL)
    }

    /// Sends the message without a notification.
    pub fn silent(self) -> Self {
        self.flags(MessageFlags::SUPPRESS_NOTIFICATIONS)
    }

    /// Adds flags.
    pub fn flags(mut self, flags: MessageFlags) -> Self {
        self.flags |= flags;
        self
    }

    /// Limits who gets notified.
    pub fn allowed_mentions(mut self, mentions: AllowedMentions) -> Self {
        self.allowed_mentions = Some(mentions);
        self
    }

    /// Switches off all buttons and menus, such as for a message whose time is over.
    pub fn disabled(mut self) -> Self {
        self.components.iter_mut().for_each(AnyComponent::disable);
        self
    }

    /// Checks Discord's limits without sending the message. Sending does the same.
    pub fn check(&self) -> Result<(), ValidationError> {
        self.clone().prepare()
    }

    /// Replies to a message in the same channel.
    pub fn reply_to(mut self, message: MessageId) -> Self {
        self.message_reference = Some(MessageReference { message_id: Some(message), ..Default::default() });
        self
    }

    /// Forwards a message.
    pub fn forward(mut self, channel: ChannelId, message: MessageId) -> Self {
        self.message_reference = Some(MessageReference {
            kind: MessageReferenceType::Forward,
            channel_id: Some(channel),
            message_id: Some(message),
            ..Default::default()
        });
        self
    }

    /// Sends at most one message for this nonce within a few minutes, which makes retries safe.
    pub fn nonce(mut self, nonce: impl Param<String>) -> Self {
        self.nonce = Some(nonce.param());
        self.enforce_nonce = true;
        self
    }
}

impl MessageBody for CreateMessage {
    fn prepare(&mut self) -> Result<(), ValidationError> {
        self.attachments = entries(&self.files).collect();
        if self.components.iter().any(is_layout) {
            self.flags |= MessageFlags::IS_COMPONENTS_V2;
        }
        let classic =
            self.content.is_some() || !self.embeds.is_empty() || self.poll.is_some() || !self.sticker_ids.is_empty();
        validate_message(self.content.as_deref(), &self.embeds, &self.components, self.flags, classic)
    }

    fn take_files(&mut self) -> Vec<File> {
        std::mem::take(&mut self.files)
    }

    fn default_mentions(&mut self, mentions: &AllowedMentions) {
        self.allowed_mentions.get_or_insert_with(|| mentions.clone());
    }

    fn only_once(&mut self) -> bool {
        if self.nonce.is_none() {
            self.nonce = Some(format!("k{:016x}", fastrand::u64(..)));
            self.enforce_nonce = true;
        }
        self.enforce_nonce
    }
}

/// Whether a top-level component needs the layout flag.
fn is_layout(component: &AnyComponent) -> bool {
    match component {
        AnyComponent::ActionRow(row) => {
            row.components.iter().any(|child| matches!(child, AnyComponent::OverflowMenu(_)))
        }
        _ => true,
    }
}

macro_rules! into_message {
    ($($ty:ty => $field:ident),*) => {$(
        impl From<$ty> for CreateMessage {
            fn from(value: $ty) -> Self {
                Self::new().$field(value)
            }
        }
    )*};
}

into_message!(
    &str => content, String => content, Embed => embed, CreatePoll => poll, File => file,
    component::Container => component, component::ActionRow => component, component::Section => component,
    component::MediaGallery => component, component::TextDisplay => component
);

/// Changes to a message. Whatever is not set stays as it is.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[non_exhaustive]
#[must_use]
pub struct EditMessage {
    /// New text.
    #[serde(skip_serializing_if = "Patch::is_keep")]
    pub content: Patch<String>,
    /// Replaces all embeds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub embeds: Option<Vec<Embed>>,
    /// Replaces all components.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub components: Option<Vec<AnyComponent>>,
    /// Who gets notified.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allowed_mentions: Option<AllowedMentions>,
    /// New flags.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub flags: Option<MessageFlags>,
    /// A poll. Discord only accepts it while the message is still a deferred answer.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub poll: Option<CreatePoll>,
    /// Files to upload.
    #[serde(skip)]
    pub files: Vec<File>,
    /// Existing attachments to keep. `None` keeps all of them unless files are added.
    #[serde(skip)]
    pub keep_attachments: Option<Vec<AttachmentId>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    attachments: Option<Vec<AttachmentEntry>>,
}

impl EditMessage {
    /// No changes.
    pub fn new() -> Self {
        Self::default()
    }

    /// Replaces the text. `None` removes it.
    pub fn content(mut self, content: impl Param<Patch<String>>) -> Self {
        self.content = content.param();
        self
    }

    /// Replaces the embeds. An empty list removes them.
    pub fn embeds(mut self, embeds: impl Param<Vec<Embed>>) -> Self {
        self.embeds = Some(embeds.param());
        self
    }

    /// Adds a component to the new set of components.
    pub fn component(mut self, component: impl Into<AnyComponent>) -> Self {
        self.components.get_or_insert_default().push(component.into());
        self
    }

    /// Removes all components.
    pub fn clear_components(mut self) -> Self {
        self.components = Some(Vec::new());
        self
    }

    /// Limits who gets notified.
    pub fn allowed_mentions(mut self, mentions: AllowedMentions) -> Self {
        self.allowed_mentions = Some(mentions);
        self
    }

    /// Replaces the flags.
    pub fn flags(mut self, flags: MessageFlags) -> Self {
        self.flags = Some(flags);
        self
    }

    /// Adds a file. Existing attachments are removed unless they are kept explicitly.
    pub fn file(mut self, file: File) -> Self {
        self.files.push(file);
        self
    }

    /// Keeps only these existing attachments. An empty list removes all.
    pub fn keep_attachments(mut self, attachments: impl IntoIterator<Item = AttachmentId>) -> Self {
        self.keep_attachments = Some(attachments.into_iter().collect());
        self
    }
}

impl MessageBody for EditMessage {
    fn prepare(&mut self) -> Result<(), ValidationError> {
        if self.keep_attachments.is_some() || !self.files.is_empty() {
            let kept = self.keep_attachments.iter().flatten().map(|&id| AttachmentEntry {
                id,
                filename: None,
                description: None,
            });
            self.attachments = Some(entries(&self.files).chain(kept).collect());
        }
        let components = self.components.as_deref().unwrap_or_default();
        if components.iter().any(is_layout) {
            self.flags = Some(self.flags.unwrap_or_default() | MessageFlags::IS_COMPONENTS_V2);
        }
        let content = if let Patch::Set(content) = &self.content { Some(content.as_str()) } else { None };
        let embeds = self.embeds.as_deref().unwrap_or_default();
        validate_message(
            content,
            embeds,
            components,
            self.flags.unwrap_or_default(),
            content.is_some() || !embeds.is_empty(),
        )
    }

    fn take_files(&mut self) -> Vec<File> {
        std::mem::take(&mut self.files)
    }

    fn default_mentions(&mut self, mentions: &AllowedMentions) {
        // Discord reads the mentions again only when the text changes.
        if matches!(self.content, Patch::Set(_)) || self.components.is_some() {
            self.allowed_mentions.get_or_insert_with(|| mentions.clone());
        }
    }
}

/// Replaces text, embeds and components, so nothing of the old message is left over.
impl From<CreateMessage> for EditMessage {
    fn from(message: CreateMessage) -> Self {
        Self {
            content: message.content.map_or(Patch::Null, Patch::Set),
            embeds: Some(message.embeds),
            components: Some(message.components),
            allowed_mentions: message.allowed_mentions,
            poll: message.poll,
            files: message.files,
            ..Self::default()
        }
    }
}

impl From<&str> for EditMessage {
    fn from(content: &str) -> Self {
        Self::new().content(content)
    }
}

impl From<String> for EditMessage {
    fn from(content: String) -> Self {
        Self::new().content(content)
    }
}

/// A message to send through a webhook.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[non_exhaustive]
#[must_use]
pub struct ExecuteWebhook {
    /// The message itself.
    #[serde(flatten)]
    pub message: CreateMessage,
    /// Name shown instead of the webhook's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    /// Avatar shown instead of the webhook's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub avatar_url: Option<String>,
    /// Creates a forum post with this title.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thread_name: Option<String>,
    /// Tags for the new forum post.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub applied_tags: Vec<ForumTagId>,
}

impl ExecuteWebhook {
    /// Sends a message with the webhook's own name and avatar.
    pub fn new(message: impl Into<CreateMessage>) -> Self {
        Self { message: message.into(), ..Self::default() }
    }

    /// Sets the shown name.
    pub fn username(mut self, username: impl Param<String>) -> Self {
        self.username = Some(username.param());
        self
    }

    /// Sets the shown avatar.
    pub fn avatar_url(mut self, url: impl Param<String>) -> Self {
        self.avatar_url = Some(url.param());
        self
    }

    /// Creates a forum post with this title.
    pub fn thread_name(mut self, name: impl Param<String>) -> Self {
        self.thread_name = Some(name.param());
        self
    }
}

impl MessageBody for ExecuteWebhook {
    fn prepare(&mut self) -> Result<(), ValidationError> {
        self.message.prepare()
    }

    fn take_files(&mut self) -> Vec<File> {
        self.message.take_files()
    }

    fn default_mentions(&mut self, mentions: &AllowedMentions) {
        self.message.default_mentions(mentions);
    }
}

impl MessageBody for CreateThread {
    fn prepare(&mut self) -> Result<(), ValidationError> {
        self.message.as_mut().map_or(Ok(()), MessageBody::prepare)
    }

    fn take_files(&mut self) -> Vec<File> {
        self.message.as_mut().map(MessageBody::take_files).unwrap_or_default()
    }

    fn default_mentions(&mut self, mentions: &AllowedMentions) {
        if let Some(message) = &mut self.message {
            message.default_mentions(mentions);
        }
    }
}

impl MessageBody for InteractionResponse {
    fn prepare(&mut self) -> Result<(), ValidationError> {
        match self {
            Self::Message(message) => message.prepare(),
            Self::Update(message) => message.prepare(),
            Self::Modal(form) => validate_modal(form),
            Self::Autocomplete(choices) if choices.len() > 25 => {
                Err(ValidationError::new("choices", format!("has {} entries, the limit is 25", choices.len())))
            }
            _ => Ok(()),
        }
    }

    fn take_files(&mut self) -> Vec<File> {
        match self {
            Self::Message(message) => message.take_files(),
            Self::Update(message) => message.take_files(),
            _ => Vec::new(),
        }
    }

    fn default_mentions(&mut self, mentions: &AllowedMentions) {
        match self {
            Self::Message(message) => message.default_mentions(mentions),
            Self::Update(message) => message.default_mentions(mentions),
            _ => {}
        }
    }
}

/// Serializes a list as one comma-separated value.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CommaList<T>(pub Vec<T>);

impl<T: std::fmt::Display> Serialize for CommaList<T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(&self.0.iter().map(ToString::to_string).collect::<Vec<_>>().join(","))
    }
}

impl<T, const N: usize> Param<CommaList<T>> for [T; N] {
    fn param(self) -> CommaList<T> {
        CommaList(self.into())
    }
}

impl<T> Param<CommaList<T>> for Vec<T> {
    fn param(self) -> CommaList<T> {
        CommaList(self)
    }
}

/// A sticker to upload to a guild.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct CreateSticker {
    /// Name, 2 to 30 characters.
    pub name: String,
    /// Description, empty or 2 to 100 characters.
    pub description: String,
    /// Search terms, up to 200 characters.
    pub tags: String,
    /// PNG, APNG, GIF or Lottie file, up to 512 KiB.
    pub file: File,
}

impl CreateSticker {
    /// A sticker without a description.
    pub fn new(name: impl Param<String>, tags: impl Param<String>, file: File) -> Self {
        Self { name: name.param(), description: String::new(), tags: tags.param(), file }
    }

    /// Sets the description.
    #[must_use]
    pub fn description(mut self, description: impl Param<String>) -> Self {
        self.description = description.param();
        self
    }
}
