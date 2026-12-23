//! What a session looks like in Discord, and the controls below it.

use std::fmt;
use std::str::FromStr;

use kido::model::body::AllowedMentions;
use kido::model::component::{ActionRow, Button, ButtonStyle, SelectOption};
use kido::model::{Attachment, CreateMessage, ModalForm};
use kido::prelude::{Component, Modal};

use crate::audit::Outcome;
use crate::explore::{self, DEEPEST};
use crate::redact::Redactor;
use crate::session::{Session, Shown, State};
use crate::text::{code_block, duration, escape_fences, last_page, truncate};

pub(crate) const SUMMARY: &str = "summary";

macro_rules! actions {
    ($($(#[$meta:meta])* $name:ident = $code:literal,)*) => {
        /// What a control does.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub(crate) enum Action {
            $($(#[$meta])* $name,)*
        }

        impl fmt::Display for Action {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(match self { $(Self::$name => $code,)* })
            }
        }

        impl FromStr for Action {
            type Err = ();

            fn from_str(code: &str) -> Result<Self, ()> {
                Ok(match code { $($code => Self::$name,)* _ => return Err(()) })
            }
        }
    };
}

actions! {
    FirstPage = "first",
    PreviousPage = "previous",
    AskPage = "page",
    NextPage = "next",
    LastPage = "last",
    Rerun = "rerun",
    Edit = "edit",
    File = "file",
    Raw = "raw",
    Delete = "delete",
    Keep = "keep",
    /// Takes the controls away.
    Close = "close",
    Compare = "diff",
    Back = "back",
    Home = "home",
    Open = "open",
    Depth = "depth",
    Stop = "stop",
    Send = "send",
    Pause = "pause",
    Resume = "resume",
    Confirm = "confirm",
    Cancel = "cancel",
}

/// A button or menu below a reply.
#[derive(Component)]
#[component("gyo:{session}:{action}")]
pub(crate) struct Control {
    pub session: String,
    pub action: Action,
}

#[derive(Modal)]
#[modal("gyo:{session}:page", title = "Go to page")]
pub(crate) struct PageForm {
    pub session: String,
    /// Page
    #[input(max = 6)]
    pub page: String,
}

#[derive(Modal)]
#[modal("gyo:{session}:edit", title = "Edit and run")]
pub(crate) struct EditForm {
    pub session: String,
    /// Code
    #[input(paragraph, max = 4000)]
    pub code: String,
}

#[derive(Modal)]
#[modal("gyo:{session}:send", title = "Send input")]
pub(crate) struct SendForm {
    pub session: String,
    /// Input, a new line is added
    #[input(paragraph, max = 4000)]
    pub text: Option<String>,
}

/// What `/gyo` opens.
#[derive(Modal)]
#[modal("gyo:new:{mode}:{private}", title = "Gyo")]
pub(crate) struct CodeForm {
    pub mode: String,
    pub private: bool,
    /// Code
    #[input(paragraph, max = 4000, description = "Leave this empty to run a file instead.")]
    pub code: Option<String>,
    /// Or a text file of up to 1 MB
    pub file: Option<Attachment>,
}

/// A message that is never more than text and controls, and notifies nobody.
pub(crate) fn plain(text: &str) -> CreateMessage {
    CreateMessage::new().content(truncate(text, 2000)).allowed_mentions(AllowedMentions::none())
}

fn row(buttons: impl IntoIterator<Item = Button>) -> ActionRow {
    ActionRow::new(buttons)
}

struct Controls<'a>(&'a str);

impl Controls<'_> {
    fn control(&self, action: Action) -> Control {
        Control { session: self.0.to_owned(), action }
    }

    fn button(&self, action: Action, emoji: &str) -> Button {
        Button::new().style(ButtonStyle::Secondary).emoji(emoji).custom_id(self.control(action).custom_id())
    }

    fn labeled(&self, action: Action, label: &str) -> Button {
        self.control(action).button(label).style(ButtonStyle::Secondary)
    }
}

/// Entries of a menu that are keys. The other two are for turning pages.
pub(crate) const KEYS: usize = 23;

pub(crate) fn render(session: &Session, state: &State, redactor: &Redactor) -> CreateMessage {
    let hide = |text: &str| redactor.redact(text).into_owned();
    let controls = Controls(&session.id);
    let block = |text: &str| code_block(&escape_fences(text), &hide(&state.language));
    match &state.shown {
        Shown::Running => plain("-# ⏳ running"),
        Shown::Confirm(reason) => {
            let input = truncate(&hide(&state.input.body), 1500);
            plain(&format!("⚠️ **This input {}.** Run it?\n{}", hide(reason), block(&input))).component(row([
                controls.labeled(Action::Confirm, "Run it").style(ButtonStyle::Danger),
                controls.labeled(Action::Cancel, "Cancel"),
            ]))
        }
        Shown::Markdown => {
            plain(&state.output).component(row([controls.button(Action::Delete, "🗑️").style(ButtonStyle::Danger)]))
        }
        Shown::Live(live) => {
            let text = format!("{}\n{}", block(&last_page(&state.output)), status(state, &hide));
            let stop = |label| controls.labeled(Action::Stop, label).style(ButtonStyle::Danger);
            let buttons = if live.input.is_some() {
                [stop("Kill"), controls.labeled(Action::Send, "Send input")]
            } else if state.paused {
                [controls.labeled(Action::Resume, "Resume").style(ButtonStyle::Primary), stop("Stop")]
            } else {
                [controls.labeled(Action::Pause, "Pause"), stop("Stop")]
            };
            plain(&text).component(row(buttons))
        }
        Shown::Code | Shown::Value { .. } => {
            let page = state.pages.get(state.page).map(String::as_str).unwrap_or_default();
            // The page has no fences left, and it is already without secrets.
            let mut message = plain(&format!("{}\n{}", code_block(page, &hide(&state.language)), status(state, &hide)));
            for row in rows(&controls, state, &hide) {
                message = message.component(row);
            }
            message
        }
    }
}

fn status(state: &State, hide: &impl Fn(&str) -> String) -> String {
    let (icon, took) = match state.shown {
        Shown::Live(_) if state.paused => ("⏸️", state.started.elapsed()),
        Shown::Live(_) => ("⏳", state.started.elapsed()),
        _ if state.outcome == Outcome::Ok => ("✅", state.took),
        _ => ("❌", state.took),
    };
    let mut parts = vec![hide(&state.mode), duration(took)];
    if !matches!(state.shown, Shown::Live(_)) {
        if state.pages.len() > 1 {
            parts.push(format!("page {}/{}", state.page + 1, state.pages.len()));
        }
        if matches!(state.shown, Shown::Value { .. }) && !state.path.is_empty() {
            parts.push(explore::breadcrumb(&state.path, 60, hide));
        }
        if state.pinned {
            parts.push("kept".to_owned());
        }
    }
    parts.extend(state.status.iter().map(|part| truncate(&hide(part), 40)));
    // A line break would end the small text.
    format!("-# {icon} {}", truncate(&parts.join(" · ").replace('\n', " "), 120))
}

fn rows(controls: &Controls<'_>, state: &State, hide: &impl Fn(&str) -> String) -> Vec<ActionRow> {
    let mut rows = Vec::new();
    let (page, last) = (state.page, state.pages.len() - 1);
    if last > 0 {
        let turn = |action, emoji, disabled| controls.button(action, emoji).disabled(disabled);
        rows.push(row([
            turn(Action::FirstPage, "⏮️", page == 0),
            turn(Action::PreviousPage, "◀️", page == 0),
            controls.labeled(Action::AskPage, &format!("{} / {}", page + 1, last + 1)).disabled(last < 2),
            turn(Action::NextPage, "▶️", page == last),
            turn(Action::LastPage, "⏭️", page == last),
        ]));
    }
    let again = [controls.button(Action::Rerun, "🔁"), controls.button(Action::Edit, "✏️")];
    let others = [
        controls.button(Action::File, "📄"),
        controls.button(Action::Raw, "📋"),
        controls.button(Action::Delete, "🗑️").style(ButtonStyle::Danger),
    ];
    rows.push(row(again.into_iter().filter(|_| !state.once).chain(others)));
    let kept = if state.pinned { ButtonStyle::Success } else { ButtonStyle::Secondary };
    let mut more = vec![controls.button(Action::Keep, "📌").style(kept), controls.button(Action::Close, "⏹️")];
    if state.previous.is_some() {
        more.push(controls.labeled(Action::Compare, "Diff"));
    }
    if !state.path.is_empty() {
        more.extend([controls.button(Action::Back, "⬅️"), controls.button(Action::Home, "🏠")]);
    }
    rows.push(row(more));
    if let Some(value) = state.open_value() {
        let entries = explore::entries(value);
        if !entries.is_empty() {
            rows.push(keys(controls, state, &entries, hide));
        }
        if value.is_array() || value.is_object() {
            let depth = |depth: u8| {
                let selected = depth == state.depth;
                SelectOption::new(format!("Depth {depth}"), depth.to_string()).selected(selected)
            };
            let menu = controls.control(Action::Depth).string_select((0..=DEEPEST).map(depth));
            rows.push(ActionRow::new([menu]));
        }
    }
    rows
}

fn keys(
    controls: &Controls<'_>,
    state: &State,
    entries: &[(explore::Step, &serde_json::Value)],
    hide: &impl Fn(&str) -> String,
) -> ActionRow {
    let pages = entries.len().div_ceil(KEYS);
    let page = state.keys.min(pages - 1);
    let shown = entries.iter().enumerate().skip(page * KEYS).take(KEYS);
    let mut options = Vec::new();
    if page > 0 {
        options.push(SelectOption::new("Previous keys", "previous").emoji("◀️"));
    }
    options.extend(shown.map(|(index, (step, value))| explore::option(index, step, value, hide)));
    if page + 1 < pages {
        options.push(SelectOption::new("More keys", "next").emoji("▶️"));
    }
    let place = if state.path.is_empty() { "result".into() } else { explore::breadcrumb(&state.path, 60, hide) };
    let part = if pages > 1 { format!(", page {}/{pages}", page + 1) } else { String::new() };
    let menu = controls.control(Action::Open).string_select(options);
    ActionRow::new([menu.placeholder(truncate(&format!("Open a part of {place} ({}{part})", entries.len()), 150))])
}

/// The most characters that a text field takes.
const LONGEST_FIELD: usize = 4000;

/// The form to change the code of a session. It stays empty if the code has a secret in it or does not
/// fit, because running half of it could do anything.
pub(crate) fn edit_form(session: &Session, redactor: &Redactor) -> ModalForm {
    let code = session.state().input.body.clone();
    let form = EditForm::form(session.id.clone());
    let fits = code.chars().nth(LONGEST_FIELD).is_none();
    if fits && redactor.redact(&code) == code { form.prefill("code", code) } else { form }
}

#[cfg(test)]
mod tests {
    use kido::model::body::MessageBody;
    use serde_json::{Value, json};

    use super::*;
    use crate::mode::Output;
    use crate::session::{Place, Sessions};

    /// A session that shows a value, as Discord would get it.
    fn shown(value: Value, change: impl FnOnce(&mut State)) -> Value {
        let sessions = Sessions::default();
        let session = sessions.create(7.into(), 60.into(), None, None, Place::default());
        let run = session.begin("x".into(), "eval", false, crate::parse::input("x", |_| None));
        session.finish(&run, Output::value(value), &Redactor::default()).unwrap();
        let mut state = session.state();
        change(&mut state);
        state.show_value(&Redactor::default());
        let mut message = render(&session, &state, &Redactor::default());
        message.prepare().expect("Discord accepts it");
        serde_json::to_value(message).unwrap()
    }

    fn labels(row: &Value) -> Vec<&str> {
        row["components"][0]["options"].as_array().unwrap().iter().map(|o| o["label"].as_str().unwrap()).collect()
    }

    #[test]
    fn every_view_fits_into_a_message() {
        let keys = Value::Object((0..60).map(|key| (format!("key{key:02}"), json!("x".repeat(200)))).collect());
        let first = shown(keys.clone(), |state| state.previous = Some("before".into()));
        let rows = first["components"].as_array().unwrap();
        assert_eq!(rows.len(), 5);
        assert_eq!((labels(&rows[3]).len(), labels(&rows[3])[23]), (24, "More keys"));
        let last = shown(keys, |state| state.keys = 9);
        assert_eq!(labels(&last["components"][3])[0], "Previous keys");
        assert_eq!(labels(&last["components"][3]).len(), 15);
        assert_eq!(first["allowed_mentions"], json!({ "parse": [], "replied_user": false }));
        assert!(first.get("embeds").is_none() && first.get("flags").is_none());
    }

    #[test]
    fn plain_values_have_no_menus() {
        let message = shown(json!(2), |_| ());
        assert_eq!(message["components"].as_array().unwrap().len(), 2);
        assert!(message["content"].as_str().unwrap().starts_with("```js\n2\n```\n-# ✅ eval · "), "{message}");
        assert_eq!(shown(json!("a ``` b"), |_| ())["content"].as_str().unwrap().matches("```").count(), 2);
    }

    #[test]
    fn controls_fit_into_custom_ids() {
        for code in ["first", "previous", "confirm"] {
            let action: Action = code.parse().unwrap();
            let id = Control { session: "a".repeat(10), action }.custom_id();
            assert_eq!(id, format!("gyo:aaaaaaaaaa:{code}"));
        }
        assert!("nothing".parse::<Action>().is_err());
    }

    #[test]
    fn an_edit_form_never_shows_a_secret() {
        let sessions = Sessions::default();
        let session = sessions.create(7.into(), 60.into(), None, None, Place::default());
        session.begin("x".into(), "eval", false, crate::parse::input("let a = \"supersecret\"", |_| None));
        let value = |redactor| serde_json::to_value(edit_form(&session, &redactor)).unwrap().to_string();
        assert!(value(Redactor::default()).contains("supersecret"));
        assert!(!value(Redactor::new(["supersecret".to_owned()])).contains("supersecret"));
        session.begin("x".into(), "eval", false, crate::parse::input(&"supersecret".repeat(400), |_| None));
        assert!(!value(Redactor::default()).contains("supersecret"), "half of it would be there");
    }
}
