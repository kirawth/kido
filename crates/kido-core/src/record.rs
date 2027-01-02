//! Writes down what Discord sent, without private data, to repeat a bug.
//!
//! ```
//! use kido_core::client::Client;
//! use kido_core::record::Recorder;
//!
//! // After every error, the last 500 events are in a file such as `bugs/ERR-7K2F.jsonl`.
//! let bot = Client::builder("token").plugin(Recorder::on_error("bugs", 500));
//! ```
//!
//! `TestDiscord::play` of the crate `kido-test` sends such a file to a bot in a test.
//!
//! # What is removed
//!
//! Every text, such as names, messages, what was typed into options and forms, and addresses: letters become `x` and
//! digits become `0`, so the length and the markup stay. Every ID is replaced, with the same ID for the same thing.
//! Tokens are gone. What is left is what belongs to your bot: names of commands and options, and custom IDs, with the
//! IDs in them replaced. If you write private data into custom IDs yourself, it is in the file.

use std::collections::{HashMap, HashSet, VecDeque};
use std::io::Write;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};
use tokio::sync::mpsc;

use crate::client::{Client, ClientBuilder};
use crate::handler::State;
use crate::monitor::ErrorCode;
use crate::plugin::Plugin;

/// Events that wait for being written. More than that are dropped.
const QUEUE: usize = 10_000;
/// The ID that the bot has in `kido-test`.
const BOT: &str = "100000000000000001";
/// The first ID for everything else.
const FIRST: u64 = 200_000_000_000_000_000;
/// Fields that say something about Discord or the bot, and nothing about people.
const PLAIN: [&str; 11] = [
    "type",
    "status",
    "locale",
    "guild_locale",
    "preferred_locale",
    "permissions",
    "app_permissions",
    "allow",
    "deny",
    "features",
    "custom_id",
];

/// Records events. Add it as a plugin. See [`record`](crate::record).
#[derive(Clone, Debug)]
#[must_use]
pub struct Recorder {
    path: PathBuf,
    /// How many to keep until there is an error. `None` writes all of them.
    last: Option<usize>,
    with_text: bool,
}

impl Recorder {
    /// Writes every event to a file, until the bot stops. What was in the file is replaced.
    pub fn to(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into(), last: None, with_text: false }
    }

    /// Keeps the last events in memory. After an error in a handler, they are written to a file in this folder, which
    /// has the code of the error as its name.
    pub fn on_error(folder: impl Into<PathBuf>, last: usize) -> Self {
        Self { path: folder.into(), last: Some(last), with_text: false }
    }

    /// Leaves texts as they are, for a bug that depends on them. IDs and tokens are replaced anyway. Only use it with
    /// a bot of your own in a server of your own, and do not share the file.
    pub fn with_text(mut self) -> Self {
        self.with_text = true;
        self
    }
}

enum Note {
    Event { shard: Option<u32>, name: String, data: String },
    Error(ErrorCode),
}

impl<S: State> Plugin<S> for Recorder {
    fn install(self, bot: ClientBuilder<S>) -> ClientBuilder<S> {
        let (notes, queue) = mpsc::channel(QUEUE);
        let errors = notes.clone();
        bot.observe_events(move |event| {
            // Sessions are of no use to anybody else, and have keys in them.
            if !matches!(event.name, "READY" | "RESUMED") {
                let note = Note::Event { shard: event.shard, name: event.name.to_owned(), data: event.data.to_owned() };
                let _ = notes.try_send(note);
            }
        })
        .observe_errors(move |ctx, _| drop(errors.try_send(Note::Error(ctx.code))))
        .on_start(move |client: Client<S>| async move {
            let cleaner = Cleaner::new(&client, self.with_text);
            tracing::info!(path = %self.path.display(), "recording events");
            // Files are slow, so they get a thread. It ends with the bot, which has the other end of the queue, and does
            // not hold up the end of the program.
            std::thread::spawn(move || {
                if let Err(error) = write(&self, cleaner, queue) {
                    tracing::error!(%error, path = %self.path.display(), "cannot record events");
                }
            });
            Ok(())
        })
    }
}

fn write(recorder: &Recorder, mut cleaner: Cleaner, mut notes: mpsc::Receiver<Note>) -> std::io::Result<()> {
    let Some(last) = recorder.last else {
        let mut file = std::fs::File::create(&recorder.path)?;
        while let Some(note) = notes.blocking_recv() {
            if let Note::Event { shard, name, data } = note {
                // One write for each line, so that nothing is missing if the bot crashes.
                file.write_all(cleaner.line(shard, &name, &data).as_bytes())?;
            }
        }
        return Ok(());
    };
    std::fs::create_dir_all(&recorder.path)?;
    let mut kept = VecDeque::new();
    while let Some(note) = notes.blocking_recv() {
        match note {
            Note::Event { shard, name, data } => {
                if kept.len() >= last {
                    kept.pop_front();
                }
                kept.push_back((shard, name, data));
            }
            Note::Error(code) => {
                let text: String = kept.iter().map(|(shard, name, data)| cleaner.line(*shard, name, data)).collect();
                std::fs::write(Path::new(&recorder.path).join(format!("{code}.jsonl")), text)?;
            }
        }
    }
    Ok(())
}

/// Takes private data out of events.
struct Cleaner {
    ids: HashMap<String, String>,
    /// Names of commands, aliases and subcommands.
    words: HashSet<String>,
    prefixes: Vec<String>,
    with_text: bool,
}

impl Cleaner {
    fn new<S: State>(client: &Client<S>, with_text: bool) -> Self {
        let bot = [(client.application_id().to_string(), BOT.to_owned())];
        Self { ids: bot.into(), words: client.command_words(), prefixes: client.prefixes().to_vec(), with_text }
    }

    fn line(&mut self, shard: Option<u32>, name: &str, data: &str) -> String {
        let mut data = serde_json::from_str(data).unwrap_or(Value::Null);
        match name {
            "INTERACTION_CREATE" => self.interaction(&mut data),
            "MESSAGE_CREATE" | "MESSAGE_UPDATE" => self.message(&mut data),
            _ => self.value("", &mut data),
        }
        format!("{}\n", json!({ "t": name, "shard": shard, "d": data }))
    }

    /// Keeps the command at the start of a message.
    fn message(&mut self, message: &mut Value) {
        let content = message.get("content").and_then(Value::as_str).map(str::to_owned);
        self.value("", message);
        let Some(content) = content.filter(|_| !self.with_text) else { return };
        let prefix = self.prefixes.iter().find(|prefix| content.starts_with(*prefix));
        let Some(rest) = prefix.and_then(|prefix| content.get(prefix.len()..)) else { return };
        let mut start = content.len() - rest.len();
        for word in rest.split_inclusive(' ') {
            if !self.words.contains(word.trim_end()) {
                break;
            }
            start += word.len();
        }
        if let (Some(command), Some(others)) = (content.get(..start), content.get(start..)) {
            let cleaned = format!("{command}{}", self.text(others));
            if let Some(content) = message.get_mut("content") {
                *content = cleaned.into();
            }
        }
    }

    fn interaction(&mut self, interaction: &mut Value) {
        // Names of commands and options belong to the bot.
        let names = interaction.pointer("/data/name").is_some().then(|| interaction["data"].clone());
        self.value("", interaction);
        if let (Some(before), Some(data)) = (names, interaction.get_mut("data")) {
            restore_names(&before, data);
        }
        if let Some(Value::String(token)) = interaction.get_mut("token") {
            *token = "hidden".into();
        }
    }

    fn value(&mut self, key: &str, value: &mut Value) {
        match value {
            Value::String(text) => {
                *text = if matches!(key, "token" | "session_id") {
                    "hidden".into()
                } else if PLAIN.contains(&key) || self.with_text || is_time(text) {
                    self.replace_ids(text, str::to_owned)
                } else if is_image(text) {
                    // Has to stay one, or the event cannot be read.
                    "0".repeat(32)
                } else {
                    self.text(text)
                };
            }
            Value::Array(values) => values.iter_mut().for_each(|value| self.value(key, value)),
            Value::Object(entries) => {
                let cleaned = std::mem::take(entries).into_iter().map(|(key, mut value)| {
                    self.value(&key, &mut value);
                    (self.replace_ids(&key, str::to_owned), value)
                });
                *entries = cleaned.collect::<Map<_, _>>();
            }
            _ => {}
        }
    }

    /// Keeps the shape of a text.
    fn text(&mut self, text: &str) -> String {
        if self.with_text {
            return self.replace_ids(text, str::to_owned);
        }
        self.replace_ids(text, |text| {
            let hidden = text.chars().map(|char| match char {
                _ if char.is_uppercase() => 'X',
                _ if char.is_alphabetic() => 'x',
                _ if char.is_numeric() => '0',
                _ => char,
            });
            hidden.collect()
        })
    }

    /// Replaces IDs, and handles everything between them with `other`.
    fn replace_ids(&mut self, text: &str, other: impl Fn(&str) -> String) -> String {
        let mut replaced = String::with_capacity(text.len());
        let mut rest = text;
        while let Some(start) = rest.find(|char: char| char.is_ascii_digit()) {
            let (before, digits) = rest.split_at(start);
            let end = digits.find(|char: char| !char.is_ascii_digit()).unwrap_or(digits.len());
            let (number, after) = digits.split_at(end);
            replaced.push_str(&other(before));
            if (17..=20).contains(&number.len()) {
                let next = (FIRST + self.ids.len() as u64).to_string();
                replaced.push_str(self.ids.entry(number.to_owned()).or_insert(next));
            } else {
                replaced.push_str(&other(number));
            }
            rest = after;
        }
        replaced.push_str(&other(rest));
        replaced
    }
}

/// Puts the names of a command and its options back.
fn restore_names(before: &Value, after: &mut Value) {
    if let (Some(name), Some(place)) = (before.get("name"), after.get_mut("name")) {
        *place = name.clone();
    }
    let options = before.get("options").and_then(Value::as_array);
    if let (Some(before), Some(Value::Array(after))) = (options, after.get_mut("options")) {
        before.iter().zip(after).for_each(|(before, after)| restore_names(before, after));
    }
}

/// Whether this is a time such as `2027-01-02T10:00:00+00:00`.
fn is_time(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() >= 19
        && bytes.get(4) == Some(&b'-')
        && bytes.get(10) == Some(&b'T')
        && bytes.iter().all(|byte| byte.is_ascii_digit() || b"-:T.+Z".contains(byte))
}

/// Whether this is the hash of a picture.
fn is_image(text: &str) -> bool {
    let hash = text.strip_prefix("a_").unwrap_or(text);
    hash.len() == 32 && hash.bytes().all(|byte| byte.is_ascii_hexdigit())
}

impl<S> Client<S> {
    /// Every word that can be part of the name of a command.
    fn command_words(&self) -> HashSet<String> {
        let mut words = HashSet::new();
        let mut waiting = self.commands();
        while let Some(command) = waiting.pop() {
            words.extend(command.name.split(' ').map(str::to_owned));
            words.extend(command.aliases.iter().chain(command.shortcuts).map(|name| (*name).to_owned()));
            waiting.extend(&command.subcommands);
        }
        words
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cleaner(with_text: bool) -> Cleaner {
        Cleaner {
            ids: [("111111111111111111".to_owned(), BOT.to_owned())].into(),
            words: ["warn", "add"].map(str::to_owned).into(),
            prefixes: vec!["!".to_owned()],
            with_text,
        }
    }

    fn clean(cleaner: &mut Cleaner, name: &str, data: &Value) -> Value {
        serde_json::from_str::<Value>(&cleaner.line(Some(0), name, &data.to_string())).unwrap()["d"].clone()
    }

    #[test]
    fn nothing_private_is_left() {
        let mut cleaner = cleaner(false);
        let event = json!({
            "id": "333333333333333333", "application_id": "111111111111111111", "token": "secret-token",
            "member": { "nick": "Mia 7", "permissions": "2048", "user": {
                "id": "444444444444444444", "username": "mia", "avatar": "0123456789abcdef0123456789abcdef" } },
            "data": { "id": "555555555555555555", "name": "warn", "type": 1,
                "options": [{ "name": "reason", "type": 3, "value": "Ask Tom at +49 123, <@444444444444444444>" }],
                "resolved": { "users": { "444444444444444444": { "id": "444444444444444444", "email": "m@x.de" } } } },
            "message": { "timestamp": "2027-01-02T10:00:00+00:00",
                "components": [{ "type": 2, "custom_id": "close:444444444444444444" }] },
        });
        let cleaned = clean(&mut cleaner, "INTERACTION_CREATE", &event);
        let mia = cleaned["member"]["user"]["id"].as_str().unwrap();
        assert_eq!(
            cleaned,
            json!({
                "id": cleaned["id"], "application_id": BOT, "token": "hidden",
                "member": { "nick": "Xxx 0", "permissions": "2048", "user": {
                    "id": mia, "username": "xxx", "avatar": "00000000000000000000000000000000" } },
                "data": { "id": cleaned["data"]["id"], "name": "warn", "type": 1,
                    "options": [{ "name": "reason", "type": 3, "value": format!("Xxx Xxx xx +00 000, <@{mia}>") }],
                    "resolved": { "users": { mia: { "id": mia, "email": "x@x.xx" } } } },
                "message": { "timestamp": "2027-01-02T10:00:00+00:00",
                    "components": [{ "type": 2, "custom_id": format!("close:{mia}") }] },
            })
        );
        assert!(mia.starts_with("2000000000000000"));
    }

    #[test]
    fn commands_in_messages_stay() {
        let mut first = cleaner(false);
        for (content, expected) in
            [("!warn add Tom 5", "!warn add Xxx 0"), ("!hello add", "!xxxxx xxx"), ("warn Tom", "xxxx Xxx"), ("!", "!")]
        {
            assert_eq!(clean(&mut first, "MESSAGE_CREATE", &json!({ "content": content }))["content"], expected);
        }
        let event = json!({ "content": "Hi 444444444444444444" });
        assert_eq!(clean(&mut cleaner(true), "MESSAGE_CREATE", &event)["content"], format!("Hi {}", FIRST + 1));
    }
}
