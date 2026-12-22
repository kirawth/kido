use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use kido::client::Client;
use kido::model::event::MessageCreate;
use kido::model::{ChannelId, GuildId, UserId};
use kido::{Error, Result};
use serde_json::Value;
use tokio::sync::{Notify, mpsc, watch};

use crate::audit::Outcome;
use crate::console::Console;
use crate::parse::Flags;
use crate::session::{LiveView, Session};
use crate::{BoxFuture, view};

type Run<S> = Box<dyn Fn(ModeContext<S>) -> BoxFuture<'static, Result<Output>> + Send + Sync>;

/// Something an owner can run, such as `cache` or `eval`.
///
/// ```
/// use gyo::{Gyo, Mode, Output};
///
/// let greet = Mode::new("greet", "Greet someone", |ctx| async move {
///     Ok(Output::markdown(format!("Hello, {}!", ctx.input())))
/// })
/// .usage("greet <name>")
/// .example("greet Mia");
///
/// let gyo: Gyo = Gyo::builder().mode(greet).build();
/// ```
pub struct Mode<S = ()> {
    pub(crate) name: String,
    pub(crate) aliases: Vec<String>,
    pub(crate) description: String,
    pub(crate) usage: String,
    pub(crate) examples: Vec<String>,
    pub(crate) once: bool,
    pub(crate) run: Run<S>,
}

impl<S> fmt::Debug for Mode<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Mode").field("name", &self.name).finish_non_exhaustive()
    }
}

impl<S> Mode<S> {
    /// A mode with a name and a short description for `help`.
    ///
    /// The name can have up to 32 lower-case letters, digits, `-`, `_` and `.`. A mode replaces a
    /// built-in one with the same name.
    pub fn new<F, Fut>(name: impl Into<String>, description: impl Into<String>, run: F) -> Self
    where
        F: Fn(ModeContext<S>) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<Output>> + Send + 'static,
    {
        let name = name.into();
        Self {
            usage: name.clone(),
            name,
            aliases: Vec::new(),
            description: description.into(),
            examples: Vec::new(),
            once: false,
            run: Box::new(move |ctx| Box::pin(run(ctx))),
        }
    }

    /// Adds another name.
    #[must_use]
    pub fn alias(mut self, alias: impl Into<String>) -> Self {
        self.aliases.push(alias.into());
        self
    }

    /// Shows how to use it, such as `cat <path>`.
    #[must_use]
    pub fn usage(mut self, usage: impl Into<String>) -> Self {
        self.usage = usage.into();
        self
    }

    /// Adds an example.
    #[must_use]
    pub fn example(mut self, example: impl Into<String>) -> Self {
        self.examples.push(example.into());
        self
    }

    /// Leaves out the buttons that run it again.
    #[must_use]
    pub fn once(mut self) -> Self {
        self.once = true;
        self
    }

    /// Whether every name can be typed and fits into a custom ID.
    pub(crate) fn has_valid_names(&self) -> bool {
        [&self.name].into_iter().chain(&self.aliases).all(|name| {
            let valid = |char: char| char.is_ascii_lowercase() || char.is_ascii_digit() || "$_.-".contains(char);
            (1..=32).contains(&name.len()) && name.chars().all(valid) && !name.starts_with(['-', '.', '_'])
        })
    }
}

/// What a mode shows.
#[derive(Clone, Debug)]
#[must_use]
pub struct Output {
    pub(crate) body: Body,
    pub(crate) language: String,
    pub(crate) status: Vec<String>,
    pub(crate) outcome: Outcome,
    pub(crate) took: Option<Duration>,
}

#[derive(Clone, Debug)]
pub(crate) enum Body {
    Code(String),
    Markdown(String),
    Value {
        value: Value,
        /// Text to show above it.
        printed: String,
    },
}

impl Output {
    fn new(body: Body, language: &str) -> Self {
        Self { body, language: language.to_owned(), status: Vec::new(), outcome: Outcome::Ok, took: None }
    }

    /// Text in a code block, with pages if it is long.
    pub fn code(text: impl Into<String>) -> Self {
        Self::new(Body::Code(text.into()), "")
    }

    /// A short message with Discord's formatting and without controls.
    pub fn markdown(text: impl Into<String>) -> Self {
        Self::new(Body::Markdown(text.into()), "")
    }

    /// A value to look into with the menus.
    pub fn value(value: impl Into<Value>) -> Self {
        Self::new(Body::Value { value: value.into(), printed: String::new() }, "js")
    }

    /// Marks it as a failure.
    pub fn failed(mut self) -> Self {
        self.outcome = Outcome::Failed;
        self
    }

    /// Colors the code block, with a name Discord knows such as `rs` or `json`.
    pub fn language(mut self, language: impl Into<String>) -> Self {
        self.language = language.into();
        self
    }

    /// Adds something to the line below the output.
    pub fn status(mut self, status: impl Into<String>) -> Self {
        self.status.push(status.into());
        self
    }
}

/// What a mode gets.
pub struct ModeContext<S = ()> {
    pub(crate) console: Arc<Console<S>>,
    pub(crate) client: Client<S>,
    pub(crate) session: Arc<Session>,
    pub(crate) input: String,
    pub(crate) flags: Flags,
    pub(crate) cancel: Cancel,
    pub(crate) editor: Arc<Editor>,
}

impl<S> fmt::Debug for ModeContext<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ModeContext").field("session", &self.session.id).finish_non_exhaustive()
    }
}

impl<S: Send + Sync + 'static> ModeContext<S> {
    /// The bot.
    pub fn client(&self) -> &Client<S> {
        &self.client
    }

    /// What follows the name of the mode and its flags, without the code block around it.
    pub fn input(&self) -> &str {
        &self.input
    }

    /// Whether a flag such as `--verbose` is there.
    pub fn flag(&self, name: &str) -> bool {
        self.flags.is_on(name)
    }

    /// The value of a flag such as `--limit=5`.
    pub fn flag_value(&self, name: &str) -> Option<&str> {
        self.flags.value(name)
    }

    /// The owner who runs it.
    pub fn user_id(&self) -> UserId {
        self.session.owner
    }

    /// Where it was run.
    pub fn channel_id(&self) -> ChannelId {
        self.session.channel
    }

    /// The guild where it was run. `None` in direct messages.
    pub fn guild_id(&self) -> Option<GuildId> {
        self.session.guild
    }

    /// The message that ran it. `None` for `/gyo`.
    pub fn message(&self) -> Option<&MessageCreate> {
        self.session.trigger.as_deref()
    }

    /// Hides secrets. Whatever a mode returns goes through this anyway, but text has to go through it
    /// before a part of it is cut off.
    pub fn redact(&self, text: &str) -> String {
        self.console.redactor.redact(text).into_owned()
    }

    /// Waits until the owner stops this run or the bot stops. The mode should return then.
    pub async fn stopped(&self) {
        self.cancel.cancelled().await;
    }

    /// Shows something that changes while the mode runs, with buttons to pause and stop it.
    ///
    /// `render` makes the text, and [`Live::update`] calls for it. The message changes at most every 1.2
    /// seconds, however often that happens.
    pub async fn live(&self, render: impl Fn() -> String + Send + Sync + 'static) -> Live {
        self.show_live(LiveView { language: String::new(), render: Arc::new(render), input: None }).await
    }

    /// Like [`live`](Self::live), for a command that can read what the owner sends.
    #[cfg_attr(not(feature = "shell"), allow(dead_code, reason = "only the shell needs it"))]
    pub(crate) async fn live_command(
        &self,
        render: impl Fn() -> String + Send + Sync + 'static,
    ) -> (Live, mpsc::UnboundedReceiver<String>) {
        let (send, receive) = mpsc::unbounded_channel();
        let view = LiveView { language: "ansi".into(), render: Arc::new(render), input: Some(send) };
        (self.show_live(view).await, receive)
    }

    async fn show_live(&self, live: LiveView) -> Live {
        if self.session.go_live(live, &self.cancel, &self.console.redactor) {
            self.console.show(self.client.http(), &self.session).await;
        }
        Live { editor: self.editor.clone(), session: self.session.clone(), cancel: self.cancel.clone() }
    }
}

/// A message that changes while a mode runs, from [`ModeContext::live`].
pub struct Live {
    editor: Arc<Editor>,
    session: Arc<Session>,
    cancel: Cancel,
}

impl fmt::Debug for Live {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Live").field("session", &self.session.id).finish_non_exhaustive()
    }
}

impl Live {
    /// Shows the newest text soon.
    pub fn update(&self) {
        if !self.is_paused() {
            self.editor.changed.notify_one();
        }
    }

    /// Whether the owner paused it.
    pub fn is_paused(&self) -> bool {
        self.session.is_paused()
    }

    /// Waits until the owner stops it or the bot stops.
    pub async fn stopped(&self) {
        self.cancel.cancelled().await;
    }
}

/// Tells when a live message has to change.
#[derive(Default)]
pub(crate) struct Editor {
    pub changed: Notify,
    pub finished: Cancel,
}

/// A signal that is given once.
#[derive(Clone)]
pub(crate) struct Cancel(Arc<watch::Sender<bool>>);

impl Default for Cancel {
    fn default() -> Self {
        Self(Arc::new(watch::Sender::new(false)))
    }
}

impl Cancel {
    pub fn cancel(&self) {
        self.0.send_replace(true);
    }

    #[cfg_attr(not(feature = "eval"), allow(dead_code, reason = "only scripts need it"))]
    pub fn is_cancelled(&self) -> bool {
        *self.0.borrow()
    }

    pub async fn cancelled(&self) {
        // The sender lives as long as `self`, so there is always an answer.
        let _ = self.0.subscribe().wait_for(|&cancelled| cancelled).await;
    }

    pub fn is(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// Runs queries for the `sql` mode.
///
/// ```
/// use gyo::SqlAdapter;
/// use serde_json::{Value, json};
///
/// struct Database;
///
/// impl SqlAdapter for Database {
///     async fn query(&self, query: &str) -> kido::Result<Value> {
///         // Ask the database here. A list of objects is shown as a table.
///         Ok(json!([{ "id": 1, "name": "Mia" }]))
///     }
/// }
///
/// let gyo: gyo::Gyo = gyo::Gyo::builder().sql(Database).build();
/// ```
pub trait SqlAdapter: Send + Sync + 'static {
    /// Runs a query. A list of objects is shown as a table.
    fn query(&self, query: &str) -> impl Future<Output = Result<Value>> + Send;
}

/// Runs commands for the `redis` mode.
pub trait RedisAdapter: Send + Sync + 'static {
    /// Runs a command, given as its words, such as `["GET", "key"]`.
    fn command(&self, words: Vec<String>) -> impl Future<Output = Result<Value>> + Send;
}

/// An error with everything that caused it.
pub(crate) fn describe(error: &Error) -> String {
    let mut text = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        text.push_str(&format!("\nCaused by: {cause}"));
        source = cause.source();
    }
    text
}

/// The modes by name.
pub(crate) struct Modes<S>(Vec<Mode<S>>);

impl<S> Modes<S> {
    /// Later modes replace earlier ones.
    pub fn new(modes: Vec<Mode<S>>) -> Self {
        let mut kept: Vec<Mode<S>> = Vec::new();
        for mode in modes {
            kept.retain(|other| other.name != mode.name);
            kept.push(mode);
        }
        Self(kept)
    }

    /// Finds a mode by its name or an alias.
    pub fn get(&self, name: &str) -> Option<&Mode<S>> {
        let by_name = self.0.iter().find(|mode| mode.name == name);
        by_name.or_else(|| self.0.iter().rev().find(|mode| mode.aliases.iter().any(|alias| alias == name)))
    }

    /// Those worth listing.
    pub fn list(&self) -> impl Iterator<Item = &Mode<S>> {
        self.0.iter().filter(|mode| mode.name != view::SUMMARY)
    }
}
