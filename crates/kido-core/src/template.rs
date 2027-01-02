//! Messages with gaps, such as a welcome message that the admins of a server write themselves.
//!
//! A [`Template`] is read from the JSON of a message: the form that Discord and most bots use, or what the website
//! Discohook exports. In every text, `{user.mention}` and the like are replaced with [`Values`].
//!
//! ```
//! use kido_core::template::{Template, Values};
//! # use kido_core::model::User;
//! # fn example(user: &User) -> Result<(), Box<dyn std::error::Error>> {
//! let template = Template::from_json(r#"{ "content": "Welcome {user.mention}, you are number {count}!" }"#)?;
//! let message = template.fill(&Values::new().user(user).text("count", 500))?;
//! # Ok(()) }
//! ```
//!
//! What users chose themselves, such as their name, is shown as they typed it. It can neither contain markup, nor
//! mention somebody, nor fill in another gap.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::{self, Display};

use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::model::component::AnyComponent;
use crate::model::*;
use crate::text::escape;

/// The flags that a template may set.
const FLAGS: MessageFlags =
    MessageFlags::SUPPRESS_EMBEDS.union(MessageFlags::SUPPRESS_NOTIFICATIONS).union(MessageFlags::IS_COMPONENTS_V2);

/// A message with gaps. See [`template`](crate::template).
#[derive(Clone, Debug, PartialEq)]
pub struct Template(Map<String, Value>);

/// Why some JSON is no template.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum TemplateError {
    /// It is not JSON, or something in the message has the wrong type.
    #[error("this is not the JSON of a message: {0}")]
    Json(#[from] serde_json::Error),
    /// There is no message in it, or it is empty.
    #[error("there is no message in it")]
    Empty,
    /// [`Template::from_json`] wants one message.
    #[error("there are {0} messages in it, and only one is possible")]
    Several(usize),
    /// It has a button or menu that the bot would have to handle.
    #[error("only buttons with a link are possible")]
    Button,
}

/// The parts of a message that a template may have.
#[derive(Deserialize)]
struct Parts {
    #[serde(default)]
    content: Option<String>,
    #[serde(default)]
    embeds: Vec<Embed>,
    #[serde(default)]
    components: Vec<AnyComponent>,
    #[serde(default)]
    flags: MessageFlags,
}

impl Template {
    /// Reads one message that anybody may have written, such as an admin of a server.
    ///
    /// Buttons and menus that do more than open a link are an error, because their custom IDs could run parts of your
    /// bot that are not meant for it.
    pub fn from_json(text: &str) -> Result<Self, TemplateError> {
        let template = Self::from_own_json(text)?;
        if template.0.values().any(has_custom_id) { Err(TemplateError::Button) } else { Ok(template) }
    }

    /// Like [`from_json`](Self::from_json), for a message that you wrote yourself. All buttons and menus are fine.
    pub fn from_own_json(text: &str) -> Result<Self, TemplateError> {
        let mut all = Self::all(text)?;
        match (all.pop(), all.len()) {
            (Some(template), 0) => Ok(template),
            (None, _) => Err(TemplateError::Empty),
            (_, more) => Err(TemplateError::Several(more + 1)),
        }
    }

    /// Reads every message of an export of Discohook, or the only one. Like [`from_own_json`](Self::from_own_json), it
    /// allows all buttons.
    pub fn all(text: &str) -> Result<Vec<Self>, TemplateError> {
        let mut messages = Vec::new();
        find_messages(serde_json::from_str(text)?, &mut messages);
        messages.into_iter().map(Self::new).collect()
    }

    fn new(message: Value) -> Result<Self, TemplateError> {
        let Value::Object(mut message) = message else { return Err(TemplateError::Empty) };
        message.retain(|key, value| {
            matches!(key.as_str(), "content" | "embeds" | "components" | "flags") && !is_empty(value)
        });
        // Discohook writes `null` for what is not there.
        message.values_mut().for_each(remove_nulls);
        let is_only_flags = message.keys().all(|key| key == "flags");
        // Says at once if something has the wrong type, instead of when the message is needed.
        Parts::deserialize(Value::Object(message.clone()))?;
        if is_only_flags { Err(TemplateError::Empty) } else { Ok(Self(message)) }
    }

    /// The names of all gaps, to tell somebody about a typo. Everything in braces counts that looks like a name.
    pub fn names(&self) -> BTreeSet<String> {
        fn collect(value: &Value, names: &mut BTreeSet<String>) {
            match value {
                Value::String(text) => drop(replace(text, |name| {
                    names.insert(name.to_owned());
                    None
                })),
                Value::Array(values) => values.iter().for_each(|value| collect(value, names)),
                Value::Object(values) => values.values().for_each(|value| collect(value, names)),
                _ => {}
            }
        }
        let mut names = BTreeSet::new();
        self.0.values().for_each(|value| collect(value, &mut names));
        names
    }

    /// Makes the message. Gaps without a value stay as they are.
    ///
    /// The values can make a text too long. [`CreateMessage::check`] and sending say so.
    pub fn fill(&self, values: &Values) -> Result<CreateMessage, TemplateError> {
        fn fill(value: &mut Value, values: &Values) {
            match value {
                Value::String(text) => *text = replace(text, |name| values.0.get(name).map(String::as_str)),
                Value::Array(children) => children.iter_mut().for_each(|child| fill(child, values)),
                Value::Object(children) => children.values_mut().for_each(|child| fill(child, values)),
                _ => {}
            }
        }
        let mut message = self.0.clone();
        message.values_mut().for_each(|value| fill(value, values));
        let parts = Parts::deserialize(Value::Object(message))?;
        let mut message = CreateMessage::new().flags(parts.flags & FLAGS);
        message.content = parts.content;
        message.embeds = parts.embeds;
        message.components = parts.components;
        Ok(message)
    }

    /// The JSON of the message, as Discord understands it. [`from_json`](Self::from_json) reads it again.
    pub fn to_json(&self) -> String {
        Value::Object(self.0.clone()).to_string()
    }

    /// JSON that Discohook can import.
    pub fn to_discohook(&self) -> String {
        let mut data = self.0.clone();
        for key in ["content", "embeds"] {
            data.entry(key).or_insert(Value::Null);
        }
        json!({ "version": "d2", "messages": [{ "data": data }] }).to_string()
    }
}

/// Fails only if the message has something that Discord does not know in JSON either.
impl TryFrom<&CreateMessage> for Template {
    type Error = TemplateError;

    fn try_from(message: &CreateMessage) -> Result<Self, TemplateError> {
        Self::new(crate::model::to_value(message)?)
    }
}

/// Exports of Discohook have `messages`, each with `data`. Its backups have several of these in `backups`.
fn find_messages(value: Value, found: &mut Vec<Value>) {
    let Value::Object(mut object) = value else { return };
    for (key, inner) in [("backups", None), ("messages", Some("data"))] {
        if let Some(Value::Array(children)) = object.remove(key) {
            for mut child in children {
                match inner.and_then(|inner| child.get_mut(inner)) {
                    Some(data) => found.push(data.take()),
                    None => find_messages(child, found),
                }
            }
            return;
        }
    }
    found.push(Value::Object(object));
}

fn is_empty(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::String(text) => text.is_empty(),
        Value::Array(values) => values.is_empty(),
        _ => false,
    }
}

fn remove_nulls(value: &mut Value) {
    match value {
        Value::Array(values) => values.iter_mut().for_each(remove_nulls),
        Value::Object(values) => {
            values.retain(|_, value| !value.is_null());
            values.values_mut().for_each(remove_nulls);
        }
        _ => {}
    }
}

fn has_custom_id(value: &Value) -> bool {
    match value {
        Value::Array(values) => values.iter().any(has_custom_id),
        Value::Object(values) => values.contains_key("custom_id") || values.values().any(has_custom_id),
        _ => false,
    }
}

/// Replaces `{name}` where there is a value for it. Goes through the text once, so values are not replaced again.
fn replace<'a>(text: &str, mut value: impl FnMut(&str) -> Option<&'a str>) -> String {
    let mut filled = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('{') {
        filled.push_str(before);
        let name = after.split_once('}').filter(|(name, _)| is_name(name));
        match name.and_then(|(name, after)| Some((value(name)?, after))) {
            Some((value, after)) => {
                filled.push_str(value);
                rest = after;
            }
            None => {
                filled.push('{');
                rest = after;
            }
        }
    }
    filled.push_str(rest);
    filled
}

fn is_name(text: &str) -> bool {
    !text.is_empty() && text.chars().all(|char| char.is_alphanumeric() || "._-".contains(char))
}

/// What goes into the gaps of a [`Template`].
#[derive(Clone, Default, PartialEq, Eq)]
#[must_use]
pub struct Values(BTreeMap<String, String>);

/// Shows only the names, because the values are about users.
impl fmt::Debug for Values {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_set().entries(self.0.keys()).finish()
    }
}

impl Values {
    /// None yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// A value that shows up exactly as it is here. Markup and mentions in it have no effect.
    pub fn text(self, name: impl Into<String>, value: impl Display) -> Self {
        self.markup(name, escape(&value.to_string()))
    }

    /// A value with markup, mentions or an address. Nothing in it may come from a user.
    pub fn markup(mut self, name: impl Into<String>, value: impl Display) -> Self {
        self.0.insert(name.into(), value.to_string());
        self
    }

    /// `user.mention`, `user.name`, `user.username`, `user.id` and `user.avatar`, the address of their picture.
    pub fn user(self, user: &User) -> Self {
        self.markup("user.mention", user.mention())
            .text("user.name", user.display_name())
            .text("user.username", &user.username)
            .markup("user.id", user.id)
            .markup("user.avatar", user.avatar_url())
    }

    /// The same as [`user`](Self::user), with the name they have in this server.
    pub fn member(self, member: &Member) -> Self {
        let name = member.display_name().to_owned();
        match &member.user {
            Some(user) => self.user(user).text("user.name", name),
            None => self,
        }
    }

    /// `server.name`, `server.id` and `server.icon`, the address of its icon, if it has one.
    pub fn server(self, guild: &Guild) -> Self {
        let values = self.text("server.name", &guild.name).markup("server.id", guild.id);
        match guild.icon_url() {
            Some(icon) => values.markup("server.icon", icon),
            None => values,
        }
    }

    /// `channel.mention` and `channel.id`.
    pub fn channel(self, channel: ChannelId) -> Self {
        self.markup("channel.mention", channel.mention()).markup("channel.id", channel)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn user(name: &str) -> User {
        User { id: UserId::new(7), username: name.into(), ..Default::default() }
    }

    #[test]
    fn users_cannot_do_anything_with_their_name() {
        let template = Template::from_json(
            r#"{ "content": "Hi {user.mention} alias {user.name}! {unknown} {", "embeds": [{
                "title": "{user.name}", "thumbnail": { "url": "{user.avatar}" } }], "username": "x", "tts": true }"#,
        )
        .unwrap();
        let names = ["unknown", "user.avatar", "user.mention", "user.name"].map(str::to_owned);
        assert_eq!(template.names(), names.into());
        let filled = template.fill(&Values::new().user(&user("{user.id} **<@1>** \"}"))).unwrap();
        assert_eq!(filled.content.as_deref(), Some(r#"Hi <@7> alias {user.id} \*\*\<@1>\*\* "}! {unknown} {"#));
        assert!(filled.embeds[0].thumbnail.as_ref().unwrap().url.as_ref().unwrap().starts_with("https://cdn."));
        assert!(!filled.tts, "only the look of the message counts");
    }

    #[test]
    fn discohook_goes_both_ways() {
        let export = r#"{ "version": "d2", "messages": [{ "_id": "a", "data": { "content": null, "attachments": [],
            "embeds": [{ "title": "Rules", "color": 5814783, "footer": null, "fields": [] }],
            "components": [{ "type": 1, "components": [{ "type": 2, "style": 5, "label": "Site", "url": "https://a.b" }] }]
        } }] }"#;
        let template = Template::from_json(export).unwrap();
        let message = template.fill(&Values::new()).unwrap();
        assert_eq!((message.embeds[0].title.as_deref(), message.embeds[0].color), (Some("Rules"), Some(5_814_783)));
        assert_eq!(Template::from_json(&template.to_discohook()).unwrap(), template);
        assert_eq!(Template::from_json(&template.to_json()).unwrap(), template);
        assert_eq!(Template::try_from(&message).unwrap().fill(&Values::new()).unwrap(), message);

        let backup = format!(
            r#"{{ "version": 7, "backups": [{{ "name": "x", "messages": {} }}] }}"#,
            "[{\"data\": {\"content\": \"a\"}}, {\"data\": {\"content\": \"b\"}}]"
        );
        assert_eq!(Template::all(&backup).unwrap().len(), 2);
        assert!(matches!(Template::from_json(&backup), Err(TemplateError::Several(2))));
    }

    #[test]
    fn says_what_is_wrong() {
        let button = r#"{ "components": [{ "type": 1, "components": [
            { "type": 2, "style": 4, "label": "x", "custom_id": "ban:5" }] }] }"#;
        assert!(matches!(Template::from_json(button), Err(TemplateError::Button)));
        assert!(Template::from_own_json(button).is_ok());
        for (text, empty) in [("{}", true), (r#"{ "embeds": [], "flags": 4 }"#, true), ("[1]", true), ("{", false)] {
            let error = Template::from_json(text).unwrap_err();
            assert_eq!(matches!(error, TemplateError::Empty), empty, "{text}: {error}");
        }
        assert!(matches!(Template::from_json(r#"{ "embeds": "x" }"#), Err(TemplateError::Json(_))));
        let ephemeral = Template::from_json(r#"{ "content": "a", "flags": 68 }"#).unwrap();
        assert_eq!(ephemeral.fill(&Values::new()).unwrap().flags, MessageFlags::SUPPRESS_EMBEDS);
    }
}
