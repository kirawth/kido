//! Messages that show a value, and change with it.
//!
//! A [`Screen`] is a type that knows how to draw itself as a message, and what its buttons do. Kido stores the value,
//! finds it again when somebody clicks, and draws the message anew. So its buttons go on working after a restart, if
//! the [`storage`](crate::storage) outlives the bot.
//!
//! ```no_run
//! use kido_core::Result;
//! use kido_core::client::Client;
//! use kido_core::context::{BaseContext, ComponentContext};
//! use kido_core::handler::State;
//! use kido_core::model::CreateMessage;
//! use kido_core::model::component::{ActionRow, Button};
//! use kido_core::screen::{After, Screen, Ui};
//! use serde::{Deserialize, Serialize};
//!
//! #[derive(Serialize, Deserialize)]
//! struct Counter {
//!     count: i64,
//! }
//!
//! #[derive(Serialize)]
//! enum Press {
//!     Add(i64),
//!     Done,
//! }
//!
//! impl<S: State> Screen<S> for Counter {
//!     const NAME: &'static str = "counter";
//!     type Action = Press;
//!
//!     fn draw(&self, ui: &mut Ui<Press>) -> CreateMessage {
//!         let buttons = [
//!             Button::primary(ui.on(Press::Add(-1)), "-1"),
//!             Button::primary(ui.on(Press::Add(1)), "+1"),
//!             Button::primary(ui.on(Press::Done), "Done"),
//!         ];
//!         CreateMessage::new().content(format!("It is {}.", self.count)).component(ActionRow::new(buttons))
//!     }
//!
//!     async fn act(&mut self, action: Press, _: &ComponentContext<S>) -> Result<After> {
//!         match action {
//!             Press::Add(number) => self.count += number,
//!             Press::Done => return Ok(After::End),
//!         }
//!         Ok(After::Draw)
//!     }
//! }
//!
//! async fn show<S: State>(ctx: &BaseContext<S>) -> Result {
//!     ctx.show(Counter { count: 0 }).await?;
//!     Ok(())
//! }
//!
//! let bot = Client::builder("token").screen::<Counter>();
//! ```

use std::fmt;
use std::str::FromStr;
use std::time::Duration;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::client::Client;
use crate::context::{BaseContext, ComponentContext, Context};
use crate::denied::Denied;
use crate::handler::State;
use crate::model::*;
use crate::reply::{Place, Reply};
use crate::storage::Record;
use crate::{BoxFuture, Result};

/// How often to look for screens whose time is over, and how many to remove at once.
const SWEEP: Duration = Duration::from_secs(10 * 60);
const SWEPT: usize = 100;

/// Only possible if processes share a storage, but no cluster.
const CHANGED: &str = "somebody else changed the screen in the same moment";

/// A value that is shown as a message. See [`screen`](crate::screen).
pub trait Screen<S: State>: Serialize + DeserializeOwned + Send + Sync + 'static {
    /// The beginning of the custom IDs of its buttons. Every screen and every component needs its own.
    const NAME: &'static str;
    /// How long it stays after the last click. Then its buttons have expired.
    const KEEP: Duration = Duration::from_secs(30 * 24 * 60 * 60);
    /// What its buttons and menus do, mostly an enum. It never leaves the bot, so users cannot make one up.
    type Action: Serialize + Send + 'static;

    /// Makes the message. It should only depend on the value, because it is also called to find out what a click means.
    fn draw(&self, ui: &mut Ui<Self::Action>) -> CreateMessage;

    /// Whether this user may click. Others hear that it is not for them. Everybody may by default.
    fn may_use(&self, user: UserId) -> bool {
        let _ = user;
        true
    }

    /// Changes the value after a click. What was picked in a menu is in [`ctx.values()`](Context::values).
    ///
    /// Clicks on the same message come one after the other.
    fn act(&mut self, action: Self::Action, ctx: &ComponentContext<S>) -> impl Future<Output = Result<After>> + Send;
}

/// What happens after a click on a [`Screen`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum After {
    /// The new value is stored and shown.
    Draw,
    /// Nothing has changed.
    Stay,
    /// It is shown one last time, with its buttons off, and then forgotten.
    End,
}

/// Gives buttons and menus their custom IDs while a [`Screen`] is drawn.
pub struct Ui<A> {
    start: String,
    actions: Vec<(String, A)>,
}

impl<A> fmt::Debug for Ui<A> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Ui").field("actions", &self.actions.len()).finish_non_exhaustive()
    }
}

impl<A: Serialize> Ui<A> {
    fn new(name: &str, id: &ScreenId) -> Self {
        Self { start: format!("{name}:{id}:"), actions: Vec::new() }
    }

    /// The custom ID of a button or menu that does this. The same action gives the same ID, and two buttons of a
    /// message need different ones.
    pub fn on(&mut self, action: A) -> String {
        let text = serde_json::to_string(&action).unwrap_or_default();
        let custom_id = format!("{}{:x}", self.start, fingerprint(&text));
        self.actions.push((custom_id.clone(), action));
        custom_id
    }

    fn find(self, custom_id: &str) -> Option<A> {
        self.actions.into_iter().find(|(known, _)| known == custom_id).map(|(_, action)| action)
    }
}

/// A short number for a text. It has to stay the same in every version, because it is in messages (FNV-1a).
fn fingerprint(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3))
}

/// Names a screen that was shown, for [`Client::change_screen`].
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ScreenId(String);

impl fmt::Display for ScreenId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// The text is not the ID of a screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("this is not the ID of a screen")]
pub struct NotAScreen;

impl FromStr for ScreenId {
    type Err = NotAScreen;

    fn from_str(text: &str) -> Result<Self, NotAScreen> {
        let fits = (1..=32).contains(&text.len()) && text.bytes().all(|byte| byte.is_ascii_alphanumeric());
        fits.then(|| Self(text.to_owned())).ok_or(NotAScreen)
    }
}

/// What is in the storage.
#[derive(Serialize, Deserialize)]
struct Stored<T> {
    value: T,
    /// Where the message is. `None` if only its interaction can change it, or if that is not known yet.
    place: Option<(ChannelId, MessageId)>,
}

/// A screen from the storage, and the record to replace.
struct Found<T> {
    stored: Stored<T>,
    record: Record,
}

fn table(name: &str) -> String {
    format!("screen:{name}")
}

fn drawn<S: State, T: Screen<S>>(value: &T, id: &ScreenId) -> (CreateMessage, Ui<T::Action>) {
    let mut ui = Ui::new(T::NAME, id);
    let message = value.draw(&mut ui);
    (message, ui)
}

async fn find<S: State, T: Screen<S>>(client: &Client<S>, id: &ScreenId) -> Result<Option<Found<T>>> {
    let Some(record) = client.storage().get(&table(T::NAME), &id.0).await? else { return Ok(None) };
    if record.at.is_some_and(|until| until <= client.clock().now()) {
        return Ok(None);
    }
    match serde_json::from_str(&record.text) {
        Ok(stored) => Ok(Some(Found { stored, record })),
        Err(error) => {
            tracing::warn!(screen = T::NAME, %error, "a stored screen does not fit its type anymore");
            Ok(None)
        }
    }
}

/// Writes a screen, or removes it. Returns whether `old` was still there.
async fn write<S: State, T: Screen<S>>(
    client: &Client<S>,
    id: &ScreenId,
    old: Option<&Record>,
    new: Option<&Stored<T>>,
) -> Result<bool> {
    let record = match new {
        Some(stored) => Some(Record::new(serde_json::to_string(stored)?).at(client.clock().now() + T::KEEP)),
        None => None,
    };
    client.storage().swap(&table(T::NAME), &id.0, old, record.as_ref()).await
}

/// Handles a click.
pub(crate) fn press<S: State, T: Screen<S>>(ctx: BaseContext<S>) -> BoxFuture<'static, Result> {
    Box::pin(async move {
        let ctx: ComponentContext<S> = Context::new(ctx, ());
        let Some(InteractionData::Component(data)) = ctx.interaction().map(|interaction| &interaction.data) else {
            return Ok(());
        };
        let Some(Ok(id)) = data.custom_id.split(':').nth(1).map(str::parse::<ScreenId>) else {
            return ctx.tell(Denied::Expired).await;
        };
        // Clicks come one after the other, also if processes share the storage.
        let lock = ctx.client().lock(&lock_name::<S, T>(&id)).await?;
        let result = click::<S, T>(&ctx, &id, &data.custom_id).await;
        lock.release().await;
        result
    })
}

async fn click<S: State, T: Screen<S>>(ctx: &ComponentContext<S>, id: &ScreenId, custom_id: &str) -> Result {
    let client = ctx.client();
    let Some(Found { mut stored, record }) = find::<S, T>(client, id).await? else {
        return ctx.tell(Denied::Expired).await;
    };
    if !stored.value.may_use(ctx.user().id) {
        return ctx.tell(Denied::NotYours).await;
    }
    let (message, ui) = drawn(&stored.value, id);
    let Some(action) = ui.find(custom_id) else {
        // The user has clicked before the last change arrived.
        return ctx.update(redraw(message)).await;
    };
    let after = stored.value.act(action, ctx).await?;
    if after == After::Stay {
        return Ok(());
    }
    let shown = ctx.message().filter(|message| !message.flags.contains(MessageFlags::EPHEMERAL));
    stored.place = shown.map(|message| (message.channel_id, message.id));
    let is_over = after == After::End;
    if !write::<S, T>(client, id, Some(&record), (!is_over).then_some(&stored)).await? {
        return Err(CHANGED.into());
    }
    let (message, _) = drawn(&stored.value, id);
    ctx.update(redraw(if is_over { message.disabled() } else { message })).await
}

/// The whole message anew, without files from before.
fn redraw(message: CreateMessage) -> EditMessage {
    EditMessage::from(message).keep_attachments([])
}

/// Removes screens whose time is over.
pub(crate) async fn sweep<S: State>(client: Client<S>, name: &'static str) -> Result {
    let table = table(name);
    loop {
        let now = client.clock().now();
        let due = match client.storage().due(&table, SWEPT).await {
            Ok(due) => due,
            Err(error) => {
                tracing::warn!(%error, "cannot look for old screens");
                Vec::new()
            }
        };
        let old: Vec<_> = due.into_iter().filter(|(_, record)| record.at.is_some_and(|at| at <= now)).collect();
        let is_full = old.len() == SWEPT;
        for (id, record) in old {
            if let Err(error) = client.storage().swap(&table, &id, Some(&record), None).await {
                tracing::warn!(%error, "cannot remove an old screen");
            }
        }
        if !is_full {
            client.clock().sleep_until(now + SWEEP).await;
        }
    }
}

/// Stores the value before the message exists, because somebody may click at once.
async fn begin<S: State, T: Screen<S>>(client: &Client<S>, value: T) -> Result<(ScreenId, CreateMessage)> {
    if !client.knows_component(&format!("{}:id:action", T::NAME)) {
        return Err(
            format!("the bot does not know the screen `{}`. Add it with `ClientBuilder::screen`", T::NAME).into()
        );
    }
    let id = ScreenId(crate::schedule::new_id());
    let message = drawn(&value, &id).0;
    write::<S, T>(client, &id, None, Some(&Stored { value, place: None })).await?;
    Ok((id, message))
}

/// Notes where the message is, so that it can be changed without a click. `None` if there is no message.
async fn finish<S: State, T: Screen<S>>(client: &Client<S>, id: &ScreenId, message: Option<&Message>) -> Result {
    let lock = client.lock(&lock_name::<S, T>(id)).await?;
    // Somebody may have clicked in the meantime.
    if let Some(Found { mut stored, record }) = find::<S, T>(client, id).await? {
        stored.place = message.map(|message| (message.channel_id, message.id));
        write::<S, T>(client, id, Some(&record), stored.place.is_some().then_some(&stored)).await?;
    }
    lock.release().await;
    Ok(())
}

fn lock_name<S: State, T: Screen<S>>(id: &ScreenId) -> String {
    format!("screen:{}:{id}", T::NAME)
}

impl<S: State> Client<S> {
    /// Sends a [`Screen`] to a channel, such as a dashboard that the bot keeps up to date with
    /// [`change_screen`](Self::change_screen).
    pub async fn send_screen<T: Screen<S>>(&self, channel: ChannelId, screen: T) -> Result<ScreenId> {
        let (id, message) = begin(self, screen).await?;
        let sent = self.http().create_message(channel, message).await;
        finish::<S, T>(self, &id, sent.as_ref().ok()).await?;
        sent?;
        Ok(id)
    }

    /// Changes a [`Screen`] without a click, and draws it again. Returns `false` if there is none with this ID anymore.
    ///
    /// The bot can only change the message itself if [`send_screen`](Self::send_screen) has sent it, if it answers a
    /// prefix command, or after the first click. Messages that one user sees show the new value after their next click.
    pub async fn change_screen<T: Screen<S>>(&self, id: &ScreenId, change: impl FnOnce(&mut T) + Send) -> Result<bool> {
        let lock = self.lock(&lock_name::<S, T>(id)).await?;
        let result = change_locked(self, id, change).await;
        lock.release().await;
        result
    }
}

async fn change_locked<S: State, T: Screen<S>>(
    client: &Client<S>,
    id: &ScreenId,
    change: impl FnOnce(&mut T) + Send,
) -> Result<bool> {
    let Some(Found { mut stored, record }) = find::<S, T>(client, id).await? else { return Ok(false) };
    change(&mut stored.value);
    if !write::<S, T>(client, id, Some(&record), Some(&stored)).await? {
        return Err(CHANGED.into());
    }
    if let Some((channel, message)) = stored.place {
        client.http().update_message(channel, message, redraw(drawn(&stored.value, id).0)).await?;
    }
    Ok(true)
}

impl<S: State> BaseContext<S> {
    /// Answers with a [`Screen`]. Only the user sees it if its message is [`ephemeral`](CreateMessage::ephemeral).
    pub async fn show<T: Screen<S>>(&self, screen: T) -> Result<ScreenId> {
        let (id, message) = begin(self.client(), screen).await?;
        let reply = self.reply(message).await;
        match &reply {
            Ok(Reply { place: Place::Channel(message), .. }) => {
                finish::<S, T>(self.client(), &id, Some(message)).await?;
            }
            // Messages of an interaction are found with the first click.
            Ok(_) => {}
            Err(_) => finish::<S, T>(self.client(), &id, None).await?,
        }
        reply?;
        Ok(id)
    }
}
