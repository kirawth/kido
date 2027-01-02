//! What happens around a prefix command: who sees the answer, and what becomes of it when the message with the
//! command is edited or deleted.

use std::collections::{HashMap, VecDeque};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use tokio::time::{Instant, sleep};

use super::Client;
use crate::Result;
use crate::context::{BaseContext, ResponseError};
use crate::http::Http;
use crate::model::component::{ActionRow, Button};
use crate::model::event::MessageUpdate;
use crate::model::*;
use crate::reply::{Place, Reply};

/// How long answers are remembered at least, and how long hidden ones can be opened.
const REMEMBERED: Duration = Duration::from_secs(60 * 60);
const HIDDEN: Duration = Duration::from_secs(15 * 60);
/// The custom ID of a button that shows a hidden answer starts with this.
pub(super) const SHOW: &str = "kido.show.";

/// How a prefix command answers the user alone, for
/// [`ClientBuilder::private_answers`](super::ClientBuilder::private_answers). Discord can only hide messages that
/// belong to a slash command, a button or a form.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum PrivateAnswers {
    /// Everybody sees the answer.
    #[default]
    Show,
    /// Everybody sees it for this long.
    DeleteAfter(Duration),
    /// The answer is a direct message. If the user does not accept those, they are told so.
    DirectMessage,
    /// The message only has a button, and shows the answer to the user who clicks it. The bot keeps the answer in
    /// memory for 15 minutes.
    Button {
        /// Text of the message.
        text: String,
        /// Text of the button.
        label: String,
    },
}

impl PrivateAnswers {
    /// A message with a button that shows the answer.
    pub fn button() -> Self {
        Self::Button { text: "Only you can see the answer.".into(), label: "Show".into() }
    }
}

/// The settings for what happens around a prefix command.
#[derive(Default)]
pub(crate) struct Habits {
    pub private: PrivateAnswers,
    /// How long after a message its command runs again if it is edited.
    pub edited: Option<Duration>,
    /// Whether answers go away together with the command.
    pub delete_answers: bool,
    /// Whether the message with a command goes away once it ran.
    pub remove_commands: bool,
    answered: Mutex<HashMap<MessageId, Answered>>,
}

/// A message with a command, and the answers to it.
struct Answered {
    at: Instant,
    /// Discord also reports an edit when it only added the preview of a link.
    content: u64,
    answers: Vec<(ChannelId, MessageId)>,
    /// Counts how often the command ran.
    run: u64,
}

/// What a run of a command knows about the one before.
#[derive(Default)]
pub(crate) struct Earlier {
    /// Which run this is.
    pub run: u64,
    /// The answers that are still there.
    pub answers: VecDeque<(ChannelId, MessageId)>,
}

fn hash(text: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

impl Habits {
    fn answered(&self) -> MutexGuard<'_, HashMap<MessageId, Answered>> {
        self.answered.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether answers have to be remembered.
    fn remembers(&self) -> bool {
        self.edited.is_some() || self.delete_answers
    }

    /// Notes that a message was read. Returns `false` if it was read before with the same text.
    pub fn read(&self, message: MessageId, content: &str) -> bool {
        if !self.remembers() {
            return true;
        }
        let (now, content) = (Instant::now(), hash(content));
        let keep = self.edited.unwrap_or_default().max(REMEMBERED);
        let mut answered = self.answered();
        // Only when the map would grow, so this costs little.
        if answered.len() == answered.capacity() {
            answered.retain(|_, entry| now.duration_since(entry.at) < keep);
        }
        let entry =
            answered.entry(message).or_insert(Answered { at: now, content: !content, answers: Vec::new(), run: 0 });
        std::mem::replace(&mut entry.content, content) != content
    }

    /// Notes an answer. Returns `false` if the command ran again in the meantime, so nobody wants this one.
    fn add(&self, command: MessageId, run: u64, answer: &Message) -> bool {
        match self.answered().get_mut(&command) {
            Some(entry) if entry.run != run => return false,
            Some(entry) => entry.answers.push((answer.channel_id, answer.id)),
            None => {}
        }
        true
    }

    /// Begins another run of a command, and takes the answers of the one before.
    pub fn begin(&self, command: MessageId) -> Earlier {
        let mut answered = self.answered();
        let Some(entry) = answered.get_mut(&command) else { return Earlier::default() };
        entry.run += 1;
        Earlier { run: entry.run, answers: std::mem::take(&mut entry.answers).into() }
    }

    /// The answers to a message that is gone.
    pub fn forget(&self, command: MessageId) -> Vec<(ChannelId, MessageId)> {
        self.answered().remove(&command).map(|entry| entry.answers).unwrap_or_default()
    }

    /// Whether an edit is a command that should run again.
    pub fn is_new(&self, message: &MessageUpdate) -> bool {
        let recent = self.edited.is_some_and(|within| message.timestamp + within > Timestamp::now());
        recent && message.edited_timestamp.is_some() && self.read(message.id, &message.content)
    }
}

/// Answers that wait behind a button.
#[derive(Debug, Default)]
pub(crate) struct Hidden {
    answers: Mutex<HashMap<String, (Instant, UserId, CreateMessage)>>,
    next: AtomicU64,
}

impl Hidden {
    fn answers(&self) -> MutexGuard<'_, HashMap<String, (Instant, UserId, CreateMessage)>> {
        self.answers.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn keep(&self, command: MessageId, user: UserId, message: CreateMessage) -> String {
        let now = Instant::now();
        let id = format!("{SHOW}{command}.{}", self.next.fetch_add(1, Ordering::Relaxed));
        let mut answers = self.answers();
        if answers.len() == answers.capacity() {
            answers.retain(|_, (until, ..)| *until > now);
        }
        answers.insert(id.clone(), (now + HIDDEN, user, message));
        id
    }

    /// The user it is for, and the answer.
    pub fn get(&self, id: &str) -> Option<(UserId, CreateMessage)> {
        let (until, user, message) = self.answers().get(id)?.clone();
        (until > Instant::now()).then_some((user, message))
    }

    pub fn change(&self, id: &str, change: impl FnOnce(CreateMessage) -> CreateMessage) {
        if let Some((.., message)) = self.answers().get_mut(id) {
            *message = change(std::mem::take(message));
        }
    }

    pub fn remove(&self, id: &str) {
        self.answers().remove(id);
    }
}

/// What an edit makes of a message that was not sent yet.
pub(crate) fn apply(mut message: CreateMessage, edit: EditMessage) -> CreateMessage {
    match edit.content {
        Patch::Keep => {}
        Patch::Null => message.content = None,
        Patch::Set(content) => message.content = Some(content),
    }
    message.embeds = edit.embeds.unwrap_or(message.embeds);
    message.components = edit.components.unwrap_or(message.components);
    message.allowed_mentions = edit.allowed_mentions.or(message.allowed_mentions);
    if !edit.files.is_empty() || edit.keep_attachments.is_some() {
        message.files = edit.files;
    }
    message
}

impl<S> BaseContext<S> {
    /// Answers a prefix command.
    pub(crate) async fn answer_message(&self, command: &Message, mut message: CreateMessage) -> Result<Reply> {
        let (client, http) = (self.client(), self.http().clone());
        let habits = client.habits();
        self.0.typing.store(false, Ordering::Relaxed);
        let alone = message.flags.contains(MessageFlags::EPHEMERAL) || self.0.alone.load(Ordering::Relaxed);
        message.flags.remove(MessageFlags::EPHEMERAL);
        let private = if alone && command.guild_id.is_some() { &habits.private } else { &PrivateAnswers::Show };
        // A reply to a message that is about to go away would look broken.
        let reply =
            |message: CreateMessage| if habits.remove_commands { message } else { message.reply_to(command.id) };
        let sent = match private {
            PrivateAnswers::Show => {
                if let Some(sent) = self.edit_old_answer(&http, &message).await {
                    sent
                } else {
                    http.create_message(command.channel_id, reply(message)).await?
                }
            }
            PrivateAnswers::DeleteAfter(time) => {
                let sent = http.create_message(command.channel_id, reply(message)).await?;
                let (http, channel, id, time) = (http.clone(), sent.channel_id, sent.id, *time);
                client.spawn("private answer", async move {
                    sleep(time).await;
                    remove(&http, channel, id).await;
                    Ok(())
                });
                sent
            }
            PrivateAnswers::DirectMessage => match command.author.dm(&http, message).await {
                Ok(sent) => sent,
                Err(error) if error.discord().is_some_and(|error| error.status == 403) => {
                    return Err(ResponseError::NoDirectMessages.into());
                }
                Err(error) => return Err(error.into()),
            },
            PrivateAnswers::Button { text, label } => {
                let hidden = client.hidden().clone();
                let id = hidden.keep(command.id, command.author.id, message);
                let button = ActionRow::new([Button::primary(id.clone(), label)]);
                let message = reply(CreateMessage::new().content(text).component(button));
                let sent = http.create_message(command.channel_id, message).await?;
                self.note(&sent).await;
                return Ok(Reply { http, place: Place::Hidden(hidden, id, Box::new(sent)) });
            }
        };
        self.note(&sent).await;
        Ok(Reply { http, place: Place::Channel(Box::new(sent)) })
    }

    async fn note(&self, answer: &Message) {
        let run = self.0.earlier().run;
        let noted = self.command_message().is_none_or(|command| self.client().habits().add(command.id, run, answer));
        if !noted {
            remove(self.http(), answer.channel_id, answer.id).await;
        }
    }

    /// Turns an answer to an earlier version of the command into this one. `None` if there is none that can.
    async fn edit_old_answer(&self, http: &Http, message: &CreateMessage) -> Option<Message> {
        let (channel, id) = self.0.earlier().answers.pop_front()?;
        let mut edit = EditMessage::from(message.clone());
        edit.keep_attachments = Some(Vec::new());
        match http.update_message(channel, id, edit).await {
            Ok(message) => Some(message),
            Err(_) => {
                // It is gone, or has parts that an edit cannot change.
                remove(http, channel, id).await;
                None
            }
        }
    }

    /// Cleans up after a prefix command.
    pub(crate) async fn end_command(&self, ran: bool) {
        let old = std::mem::take(&mut self.0.earlier().answers);
        for (channel, id) in old {
            remove(self.http(), channel, id).await;
        }
        let habits = self.client().habits();
        if let Some(command) = self.command_message()
            && ran
            && habits.remove_commands
            && command.guild_id.is_some()
        {
            // The answers stay, because nobody deleted the command.
            habits.forget(command.id);
            if let Err(error) = self.http().delete_message(command.channel_id, command.id).await {
                tracing::warn!(%error, "could not remove the message with a command, which needs MANAGE_MESSAGES");
            }
        }
    }
}

/// Deletes a message that may be gone already.
pub(super) async fn remove(http: &Http, channel: ChannelId, message: MessageId) {
    if let Err(error) = http.delete_message(channel, message).await {
        tracing::debug!(%error, "could not delete an answer");
    }
}

impl<S> Client<S> {
    pub(crate) fn habits(&self) -> &Habits {
        &self.0.prefixes.habits
    }

    pub(crate) fn hidden(&self) -> &Arc<Hidden> {
        &self.0.hidden
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_text_is_read_once() {
        let habits = Habits { edited: Some(Duration::from_secs(60)), ..Habits::default() };
        let id = MessageId::new(1);
        assert!(habits.read(id, "!ping"));
        assert!(!habits.read(id, "!ping"));
        assert!(habits.read(id, "!pong"));
        let off = Habits::default();
        assert!(off.read(id, "a") && off.read(id, "a"));
    }

    #[test]
    fn hidden_answers_can_be_changed() {
        let hidden = Hidden::default();
        let message = CreateMessage::new().content("a").embed(Embed::new().title("b"));
        let id = hidden.keep(MessageId::new(1), UserId::new(2), message);
        hidden.change(&id, |message| apply(message, EditMessage::new().content("c")));
        let (user, message) = hidden.get(&id).unwrap();
        assert_eq!((user.get(), message.content.as_deref(), message.embeds.len()), (2, Some("c"), 1));
        hidden.remove(&id);
        assert!(hidden.get(&id).is_none());
    }
}
