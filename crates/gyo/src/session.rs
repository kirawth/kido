//! Replies with controls, and what they show.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use kido::model::event::MessageCreate;
use kido::model::{ChannelId, GuildId, Interaction, InteractionToken, MessageId, UserId, WebhookId};
use serde_json::Value;
use tokio::sync::mpsc;
use tokio::time::Instant;

use crate::audit::Outcome;
use crate::explore::{self, Step};
use crate::lock;
use crate::mode::{Body, Cancel, Output};
use crate::parse::Input;
use crate::redact::Redactor;
use crate::text::{escape_fences, pages};

/// How long controls work after they were last used.
const LIFETIME: Duration = Duration::from_secs(15 * 60);
/// Interaction tokens work for 15 minutes.
const TOKEN_LIFETIME: Duration = Duration::from_secs(14 * 60);

/// A reply and the runs shown in it.
pub(crate) struct Session {
    pub id: String,
    pub owner: UserId,
    pub channel: ChannelId,
    pub guild: Option<GuildId>,
    /// The message that started it.
    pub trigger: Option<Arc<MessageCreate>>,
    pub created: Instant,
    state: Mutex<State>,
}

/// Where the reply is.
#[derive(Clone, Default)]
pub(crate) struct Place {
    pub message: Option<MessageId>,
    /// Lets the bot change its answer to an interaction for a while.
    token: Option<(WebhookId, InteractionToken, Instant)>,
    /// Only the owner sees it, so only an interaction token can change it.
    pub private: bool,
}

impl Place {
    /// The answer to an interaction.
    pub fn answer(interaction: &Interaction, private: bool) -> Self {
        let mut place = Self { message: None, token: None, private };
        place.set_token(interaction);
        place
    }

    pub fn token(&self) -> Option<(WebhookId, &str)> {
        let (webhook, token, since) = self.token.as_ref()?;
        (since.elapsed() < TOKEN_LIFETIME).then(|| (*webhook, token.expose()))
    }

    pub fn set_token(&mut self, interaction: &Interaction) {
        // Answers to interactions are messages of a webhook with the ID of the application.
        let webhook = WebhookId::new(interaction.application_id.get());
        self.token = Some((webhook, interaction.token.clone(), Instant::now()));
    }
}

/// Something that changes while it runs.
pub(crate) struct LiveView {
    pub language: String,
    pub render: Arc<dyn Fn() -> String + Send + Sync>,
    /// Takes what the owner sends to a command.
    pub input: Option<mpsc::UnboundedSender<String>>,
}

pub(crate) enum Shown {
    /// Nothing yet.
    Running,
    /// A question, with the reason.
    Confirm(&'static str),
    Live(LiveView),
    Markdown,
    Code,
    Value {
        value: Value,
        printed: String,
    },
}

pub(crate) struct State {
    pub place: Place,
    /// What was typed after the trigger.
    pub raw: String,
    pub mode: String,
    pub once: bool,
    pub input: Input,
    pub shown: Shown,
    /// Text without secrets.
    pub output: String,
    pub previous: Option<String>,
    pub pages: Vec<String>,
    pub page: usize,
    pub language: String,
    pub status: Vec<String>,
    pub outcome: Outcome,
    pub took: Duration,
    pub started: Instant,
    pub paused: bool,
    pub pinned: bool,
    pub depth: u8,
    pub path: Vec<Step>,
    /// Page of the menu with the keys.
    pub keys: usize,
    expires: Instant,
    cancel: Cancel,
    stopped: bool,
    ended: bool,
}

impl Session {
    pub fn state(&self) -> MutexGuard<'_, State> {
        lock(&self.state)
    }

    /// Starts a run and stops the one before it.
    pub fn begin(&self, raw: String, mode: &str, once: bool, input: Input) -> Cancel {
        let mut state = self.state();
        state.cancel.cancel();
        state.cancel = Cancel::default();
        if !matches!(state.shown, Shown::Markdown) && !state.output.is_empty() {
            state.previous = Some(std::mem::take(&mut state.output));
        }
        state.depth = input.flags.value("depth").and_then(|depth| depth.parse().ok()).unwrap_or(state.depth);
        state.depth = state.depth.min(explore::DEEPEST);
        state.language = input.language.clone().unwrap_or_default();
        (state.raw, state.mode, state.once, state.input) = (raw, mode.to_owned(), once, input);
        state.shown = Shown::Running;
        state.status.clear();
        state.path.clear();
        (state.page, state.keys) = (0, 0);
        (state.paused, state.stopped) = (false, false);
        state.started = Instant::now();
        state.expires = Instant::now() + LIFETIME;
        state.cancel.clone()
    }

    /// Whether this run is still the one that is shown.
    fn is_current(state: &State, run: &Cancel) -> bool {
        !state.ended && state.cancel.is(run)
    }

    pub fn ask(&self, reason: &'static str) {
        self.state().shown = Shown::Confirm(reason);
    }

    pub fn go_live(&self, live: LiveView, run: &Cancel, redactor: &Redactor) -> bool {
        let output = redactor.redact(&(live.render)()).into_owned();
        let mut state = self.state();
        if !Self::is_current(&state, run) {
            return false;
        }
        state.output = output;
        state.language.clone_from(&live.language);
        state.shown = Shown::Live(live);
        true
    }

    /// Reads the newest text of something live.
    pub fn refresh_live(&self, redactor: &Redactor) {
        let render = match &self.state().shown {
            Shown::Live(live) => live.render.clone(),
            _ => return,
        };
        // The mode wrote this function, so it must not run while the state is locked.
        let output = redactor.redact(&render()).into_owned();
        let mut state = self.state();
        if matches!(state.shown, Shown::Live(_)) {
            state.output = output;
        }
    }

    pub fn is_paused(&self) -> bool {
        self.state().paused
    }

    /// Shows the result of a run. Returns how it ended, or `None` if something else is shown by now.
    pub fn finish(&self, run: &Cancel, output: Output, redactor: &Redactor) -> Option<Outcome> {
        let mut state = self.state();
        if !Self::is_current(&state, run) {
            return None;
        }
        state.outcome = if state.stopped { Outcome::Stopped } else { output.outcome };
        state.took = output.took.unwrap_or_else(|| state.started.elapsed());
        state.status = output.status;
        if !output.language.is_empty() || matches!(state.shown, Shown::Live(_)) {
            state.language = output.language;
        }
        match output.body {
            Body::Code(text) => {
                state.shown = Shown::Code;
                state.set_output(redactor.redact(&text).into_owned());
            }
            Body::Markdown(text) => {
                state.shown = Shown::Markdown;
                state.output = redactor.redact(&text).into_owned();
            }
            Body::Value { value, printed } => {
                state.shown = Shown::Value { value, printed };
                state.show_value(redactor);
            }
        }
        state.expires = Instant::now() + LIFETIME;
        Some(state.outcome)
    }

    /// The input to run again, or for the first time if it had to be confirmed. `None` if that is not
    /// possible now. The second of two quick clicks finds nothing left to do.
    pub fn take_input(&self, confirmed: bool) -> Option<String> {
        let mut state = self.state();
        let possible = match state.shown {
            Shown::Confirm(_) => confirmed,
            Shown::Running | Shown::Live(_) => false,
            _ => !confirmed,
        };
        possible.then(|| {
            state.shown = Shown::Running;
            state.raw.clone()
        })
    }

    /// Stops the run because the owner said so.
    pub fn stop(&self) {
        let mut state = self.state();
        state.stopped = true;
        state.cancel.cancel();
    }

    /// Notes that an owner used a control, which gives the controls more time.
    pub fn touch(&self, interaction: Option<&Interaction>) {
        let mut state = self.state();
        state.expires = Instant::now() + LIFETIME;
        if let Some(interaction) = interaction {
            state.place.set_token(interaction);
        }
    }
}

impl State {
    fn set_output(&mut self, output: String) {
        self.output = if output.is_empty() { "(no output)".to_owned() } else { output };
        self.pages = pages(&escape_fences(&self.output));
        self.page = self.page.min(self.pages.len() - 1);
    }

    /// The part of a value that is open. Goes back to all of it if the part is no longer there.
    pub fn open_value(&self) -> Option<&Value> {
        let Shown::Value { value, .. } = &self.shown else { return None };
        Some(explore::follow(value, &self.path).unwrap_or(value))
    }

    /// Writes the open part of a value as text.
    pub fn show_value(&mut self, redactor: &Redactor) {
        let Some(open) = self.open_value() else { return };
        let mut text = explore::show(open, self.depth, |text| redactor.redact(text).into_owned());
        if let Shown::Value { printed, value } = &self.shown
            && self.path.is_empty()
            && !printed.is_empty()
        {
            text = if value.is_null() { printed.clone() } else { format!("{printed}\n{text}") };
        }
        self.set_output(redactor.redact(&text).into_owned());
    }

    pub fn is_ended(&self) -> bool {
        self.ended
    }

    fn is_expired(&self) -> bool {
        // A command is not stopped just because nobody looks at it. It has its own time limit.
        let command = matches!(&self.shown, Shown::Running | Shown::Live(LiveView { input: Some(_), .. }));
        !self.pinned && !command && self.expires <= Instant::now()
    }
}

/// Sessions whose controls work.
#[derive(Default)]
pub(crate) struct Sessions(Mutex<HashMap<String, Arc<Session>>>);

impl Sessions {
    pub fn create(
        &self,
        owner: UserId,
        channel: ChannelId,
        guild: Option<GuildId>,
        trigger: Option<Arc<MessageCreate>>,
        place: Place,
    ) -> Arc<Session> {
        let id: String = std::iter::repeat_with(|| fastrand::digit(36)).take(10).collect();
        let now = Instant::now();
        let state = State {
            place,
            raw: String::new(),
            mode: String::new(),
            once: false,
            input: Input { mode: None, flags: Default::default(), body: String::new(), language: None },
            shown: Shown::Running,
            output: String::new(),
            previous: None,
            pages: vec![String::new()],
            page: 0,
            language: String::new(),
            status: Vec::new(),
            outcome: Outcome::Ok,
            took: Duration::ZERO,
            started: now,
            paused: false,
            pinned: false,
            depth: 1,
            path: Vec::new(),
            keys: 0,
            expires: now + LIFETIME,
            cancel: Cancel::default(),
            stopped: false,
            ended: false,
        };
        let session = Arc::new(Session {
            id: id.clone(),
            owner,
            channel,
            guild,
            trigger,
            created: now,
            state: Mutex::new(state),
        });
        lock(&self.0).insert(id, session.clone());
        session
    }

    pub fn get(&self, id: &str) -> Option<Arc<Session>> {
        lock(&self.0).get(id).cloned()
    }

    pub fn by_trigger(&self, message: MessageId) -> Option<Arc<Session>> {
        let sessions = lock(&self.0);
        sessions.values().find(|session| session.trigger.as_ref().is_some_and(|trigger| trigger.id == message)).cloned()
    }

    /// Stops what runs in a session and lets go of it.
    pub fn end(&self, session: &Session) {
        lock(&self.0).remove(&session.id);
        let mut state = session.state();
        state.ended = true;
        state.cancel.cancel();
    }

    /// Ends the sessions that nobody used for a while.
    pub fn end_expired(&self) -> Vec<Arc<Session>> {
        let all: Vec<_> = lock(&self.0).values().cloned().collect();
        let expired: Vec<_> = all.into_iter().filter(|session| session.state().is_expired()).collect();
        expired.iter().for_each(|session| self.end(session));
        expired
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn session(sessions: &Sessions) -> Arc<Session> {
        sessions.create(UserId::new(7), ChannelId::new(60), None, None, Place::default())
    }

    fn begin(session: &Session, text: &str) -> Cancel {
        session.begin(text.to_owned(), "test", false, crate::parse::input(text, |_| None))
    }

    fn live(input: bool) -> LiveView {
        let input = input.then(|| mpsc::unbounded_channel().0);
        LiveView { language: "ansi".into(), render: Arc::new(|| "live".into()), input }
    }

    #[test]
    fn ids_are_short_and_random() {
        let sessions = Sessions::default();
        let (one, two) = (session(&sessions).id.clone(), session(&sessions).id.clone());
        assert!(one.len() == 10 && one.chars().all(|char| char.is_ascii_alphanumeric()));
        assert_ne!(one, two);
    }

    #[tokio::test(start_paused = true)]
    async fn sessions_end_when_nobody_uses_them() {
        let sessions = Sessions::default();
        let (idle, used, pinned) = (session(&sessions), session(&sessions), session(&sessions));
        let (command, watching) = (session(&sessions), session(&sessions));
        for session in [&idle, &used, &pinned] {
            let run = begin(session, "1");
            session.finish(&run, Output::code("1"), &Redactor::default()).unwrap();
        }
        pinned.state().pinned = true;
        let run = begin(&command, "1");
        assert!(command.go_live(live(true), &run, &Redactor::default()));
        let stopped = begin(&watching, "1");
        assert!(watching.go_live(live(false), &stopped, &Redactor::default()));

        tokio::time::advance(LIFETIME / 2).await;
        used.touch(None);
        assert!(sessions.end_expired().is_empty());
        tokio::time::advance(LIFETIME / 2).await;
        let mut expired: Vec<_> = sessions.end_expired().iter().map(|session| session.id.clone()).collect();
        expired.sort();
        let mut expected = [idle.id.clone(), watching.id.clone()];
        expected.sort();
        assert_eq!(expired, expected);
        assert!(stopped.is_cancelled() && !run.is_cancelled());
        assert!(sessions.get(&idle.id).is_none() && sessions.get(&used.id).is_some());
    }

    #[test]
    fn a_confirmation_counts_once() {
        let sessions = Sessions::default();
        let session = session(&sessions);
        begin(&session, "x");
        assert_eq!(session.take_input(true), None, "nothing was asked");
        session.ask("does something");
        assert_eq!(session.take_input(false), None);
        assert_eq!(session.take_input(true).as_deref(), Some("x"));
        assert_eq!(session.take_input(true), None);
    }

    #[test]
    fn only_the_newest_run_is_shown() {
        let sessions = Sessions::default();
        let session = session(&sessions);
        let none = Redactor::default();
        let first = begin(&session, "a");
        let second = begin(&session, "b");
        assert!(first.is_cancelled() && !second.is_cancelled());
        assert!(!session.go_live(live(false), &first, &none));
        assert_eq!(session.finish(&first, Output::code("old"), &none), None);
        assert_eq!(session.finish(&second, Output::code("new").failed(), &none), Some(Outcome::Failed));
        assert_eq!(session.state().output, "new");

        let third = begin(&session, "c");
        session.stop();
        assert_eq!(session.finish(&third, Output::code("cut off"), &none), Some(Outcome::Stopped));
        assert_eq!(session.state().previous.as_deref(), Some("new"));

        let last = begin(&session, "d");
        sessions.end(&session);
        assert!(last.is_cancelled());
        assert_eq!(session.finish(&last, Output::code("late"), &none), None);
    }

    #[test]
    fn values_can_be_opened_and_are_redacted() {
        let session = session(&Sessions::default());
        let redactor = Redactor::new(["supersecret".to_owned()]);
        let run = begin(&session, "--depth=9 x");
        assert_eq!(session.state().depth, explore::DEEPEST);
        let mut output = Output::value(json!({ "supersecret": { "a": [1] } }));
        output.body = match output.body {
            Body::Value { value, .. } => Body::Value { value, printed: "hello".into() },
            body => body,
        };
        session.finish(&run, output, &redactor).unwrap();
        let mut state = session.state();
        assert_eq!(state.output, "hello\n{ [redacted]: { a: [1] } }");
        state.path = vec![Step::Key("supersecret".into())];
        state.show_value(&redactor);
        assert_eq!(state.output, "{ a: [1] }");
        state.path = vec![Step::Key("gone".into())];
        assert!(state.open_value().unwrap().get("supersecret").is_some());
    }
}
