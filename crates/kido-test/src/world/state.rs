//! The server as Discord would keep it, and the part of the HTTP API that changes it.

use std::collections::BTreeMap;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{Map, Value, json};

use crate::{APPLICATION_ID, Received, Reply};

/// Milliseconds of the first second of 2015, where Discord's IDs begin.
const EPOCH: u64 = 1_420_070_400_000;
/// Permissions of everybody in a new server: see, write, react, connect, speak and use commands.
const EVERYONE: u64 = 0x40 | 0x400 | 0x800 | 0x4000 | 0x8000 | 0x10000 | 0x10_0000 | 0x20_0000 | 0x8000_0000;
const ADMINISTRATOR: u64 = 8;
pub(super) const EPHEMERAL: u64 = 64;

const GUILDS: u64 = 1;
const GUILD_MEMBERS: u64 = 1 << 1;
const MESSAGE_CONTENT: u64 = 1 << 15;

/// Something the bot showed, in the order in which it did.
#[derive(Clone, Debug)]
pub(super) struct Shown {
    pub origin: Origin,
    pub what: What,
}

/// What the bot answered to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Origin {
    Interaction(String),
    Channel(String),
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum What {
    /// A new message, by its ID.
    Message(String),
    /// A changed message, by its ID.
    Change(String),
    Form(Value),
    Choices(Value),
    /// A click that was accepted without showing anything.
    Nothing,
    /// "thinking", which is no answer yet.
    Thinking,
}

/// An event for the bot.
pub(super) type Event = (String, Value);

#[derive(Default)]
pub(super) struct State {
    pub guild: String,
    pub owner: String,
    pub users: BTreeMap<String, Value>,
    pub members: BTreeMap<String, Value>,
    pub bans: BTreeMap<String, Value>,
    pub roles: BTreeMap<String, Value>,
    pub channels: BTreeMap<String, Value>,
    /// Messages of all channels. IDs grow with time.
    pub messages: BTreeMap<String, Value>,
    pub commands: Vec<Value>,
    /// Invites by their code.
    pub invites: BTreeMap<String, Value>,
    /// The newest entry first.
    pub audit_log: Vec<Value>,
    /// Interactions by their token: their ID, the user and the message with the component.
    pub interactions: BTreeMap<String, Interaction>,
    /// Who sees a message that is only for one user.
    pub seen_by: BTreeMap<String, String>,
    pub shown: Vec<Shown>,
    /// Intents of the connected bot.
    pub intents: u64,
    events: Vec<Event>,
    counter: u64,
}

#[derive(Clone, Default)]
pub(super) struct Interaction {
    pub id: String,
    pub user: String,
    pub channel: String,
    /// The message with the component, or the first answer.
    pub message: Option<String>,
    pub thinking: bool,
    /// Whether only the user will see what replaces "thinking".
    pub private: bool,
}

type Answer = Result<Value, (u16, u32, &'static str)>;

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_owned()
}

pub(super) fn number(value: &Value) -> u64 {
    value.as_u64().or_else(|| value.as_str()?.parse().ok()).unwrap_or_default()
}

fn missing(code: u32, name: &'static str) -> (u16, u32, &'static str) {
    (404, code, name)
}

impl State {
    pub fn new() -> Self {
        let mut state = Self::default();
        state.guild = state.next_id();
        let bot = json!({ "id": APPLICATION_ID.to_string(), "username": "kido", "discriminator": "0", "bot": true });
        state.users.insert(APPLICATION_ID.to_string(), bot);
        let everyone = state.guild.clone();
        state.roles.insert(everyone.clone(), role(&everyone, "@everyone", 0, EVERYONE));
        let admin = state.add_role("kido", ADMINISTRATOR);
        state.join(&APPLICATION_ID.to_string());
        state.members.get_mut(&APPLICATION_ID.to_string()).unwrap()["roles"] = json!([admin]);
        state.owner = state.add_user("owner");
        state.channel("general");
        state.events.clear();
        state
    }

    /// A new ID, made like Discord's.
    pub fn next_id(&mut self) -> String {
        self.counter += 1;
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as u64;
        // The lower bits keep the order within a millisecond.
        (((now - EPOCH) << 22) + (self.counter & 0x3f_ffff)).to_string()
    }

    /// Takes the events that the bot may see with its intents.
    pub fn take_events(&mut self) -> Vec<Event> {
        let intents = self.intents;
        let bot = APPLICATION_ID.to_string();
        let visible = |(name, mut data): Event| {
            let private = data["guild_id"].is_null();
            let needed = match name.as_str() {
                "INTERACTION_CREATE" => 0,
                "GUILD_MEMBER_ADD" | "GUILD_MEMBER_UPDATE" | "GUILD_MEMBER_REMOVE" => GUILD_MEMBERS,
                "GUILD_BAN_ADD" | "GUILD_BAN_REMOVE" | "GUILD_AUDIT_LOG_ENTRY_CREATE" => 1 << 2,
                "MESSAGE_CREATE" | "MESSAGE_UPDATE" | "MESSAGE_DELETE" if private => 1 << 12,
                "MESSAGE_CREATE" | "MESSAGE_UPDATE" | "MESSAGE_DELETE" | "MESSAGE_DELETE_BULK" => 1 << 9,
                "MESSAGE_REACTION_ADD" | "MESSAGE_REACTION_REMOVE" if private => 1 << 13,
                "MESSAGE_REACTION_ADD" | "MESSAGE_REACTION_REMOVE" => 1 << 10,
                "INVITE_CREATE" | "INVITE_DELETE" => 1 << 6,
                "VOICE_STATE_UPDATE" => 1 << 7,
                _ => GUILDS,
            };
            if needed != 0 && intents & needed == 0 {
                return None;
            }
            let hidden = name.starts_with("MESSAGE_") && data.get("content").is_some() && !private;
            let mentioned =
                data["mentions"].as_array().is_some_and(|users| users.iter().any(|user| user["id"] == *bot));
            if hidden && intents & MESSAGE_CONTENT == 0 && !mentioned && data["author"]["id"] != *bot {
                data["content"] = "".into();
                data["embeds"] = json!([]);
                data["attachments"] = json!([]);
                data["components"] = json!([]);
            }
            Some((name, data))
        };
        std::mem::take(&mut self.events).into_iter().filter_map(visible).collect()
    }

    pub fn event(&mut self, name: &str, data: Value) {
        self.events.push((name.to_owned(), data));
    }

    /// Sends an event from a recording. Returns what the bot will answer to, for an interaction.
    pub fn play(&mut self, name: &str, mut data: Value) -> Option<Origin> {
        let mut know = |message: &Value| {
            if let Some(id) = message["id"].as_str() {
                self.messages.insert(id.to_owned(), message.clone());
            }
        };
        match name {
            "MESSAGE_CREATE" => know(&data),
            "INTERACTION_CREATE" => know(&data["message"]),
            _ => {}
        }
        let mut users: Vec<Value> = vec![data["author"].clone(), data["user"].clone(), data["member"]["user"].clone()];
        users.extend(data["members"].as_array().into_iter().flatten().map(|member| member["user"].clone()));
        users.extend(
            data["data"]["resolved"]["users"].as_object().into_iter().flat_map(|users| users.values().cloned()),
        );
        for user in users.into_iter().filter(|user| user["id"].is_string()) {
            let id = text(&user["id"]);
            self.users.entry(id.clone()).or_insert(user);
            if !self.members.contains_key(&id) {
                self.join(&id);
            }
        }
        for (id, role) in data["data"]["resolved"]["roles"].as_object().into_iter().flatten() {
            self.roles.entry(id.clone()).or_insert_with(|| role.clone());
        }
        // Nobody joins in the recording just because this has to know them.
        self.events.clear();
        let channels = data["channels"].as_array().cloned().unwrap_or_default();
        let here = data["channel_id"].as_str().map(|id| json!({ "id": id, "type": 0, "name": "recorded" }));
        for channel in channels.into_iter().chain(here) {
            self.channels.entry(text(&channel["id"])).or_insert(channel);
        }
        let mut origin = None;
        if name == "INTERACTION_CREATE" {
            let id = text(&data["id"]);
            let token = format!("token-{id}");
            data["token"] = token.clone().into();
            let message = data["message"]["id"].as_str().map(str::to_owned);
            let entry =
                Interaction { id: id.clone(), channel: text(&data["channel_id"]), message, ..Default::default() };
            self.interactions.insert(token, entry);
            origin = Some(Origin::Interaction(id));
        }
        self.event(name, data);
        origin
    }

    /// An event about the server.
    fn guild_event(&mut self, name: &str, mut data: Value) {
        data["guild_id"] = self.guild.clone().into();
        self.event(name, data);
    }

    /// What a bot gets when it connects.
    pub fn guild_create(&self) -> Event {
        let all = self.intents & GUILD_MEMBERS != 0;
        let bot = APPLICATION_ID.to_string();
        let members: Vec<_> =
            self.members.iter().filter(|(id, _)| all || **id == bot).map(|(_, member)| member.clone()).collect();
        let channels: Vec<_> = self.channels.values().filter(|channel| channel["type"] != 1).cloned().collect();
        let mut guild = self.guild_json();
        guild["joined_at"] = "2024-01-01T00:00:00+00:00".into();
        guild["large"] = false.into();
        guild["unavailable"] = false.into();
        guild["member_count"] = self.members.len().into();
        guild["members"] = members.into();
        guild["channels"] = channels.into();
        for empty in ["threads", "presences", "voice_states", "stage_instances", "guild_scheduled_events"] {
            guild[empty] = json!([]);
        }
        ("GUILD_CREATE".into(), guild)
    }

    fn guild_json(&self) -> Value {
        json!({
            "id": self.guild, "name": "Test server", "owner_id": self.owner, "icon": null, "afk_timeout": 300,
            "verification_level": 0, "default_message_notifications": 0, "explicit_content_filter": 0,
            "roles": self.roles.values().collect::<Vec<_>>(), "emojis": [], "features": [], "mfa_level": 0,
            "system_channel_flags": 0, "premium_tier": 0, "preferred_locale": "en-US", "nsfw_level": 0, "stickers": [],
            "premium_progress_bar_enabled": false,
        })
    }

    /// The ID of a user by name or ID, if there is one.
    pub fn find_user(&self, name: &str) -> Option<String> {
        let name = name.trim_start_matches("<@").trim_end_matches('>').trim_start_matches('@');
        self.users.iter().find(|(id, user)| *id == name || user["username"] == name).map(|(id, _)| id.clone())
    }

    /// The ID of a user, who is made and joins if there is nobody with this name.
    pub fn add_user(&mut self, name: &str) -> String {
        if let Some(id) = self.find_user(name) {
            return id;
        }
        let id = self.next_id();
        self.add_user_with_id(&id, name);
        id
    }

    pub fn add_user_with_id(&mut self, id: &str, name: &str) {
        let user = json!({ "id": id, "username": name, "discriminator": "0", "global_name": null, "avatar": null, "bot": false });
        self.users.insert(id.to_owned(), user);
        self.join(id);
    }

    pub fn join(&mut self, user: &str) {
        let member = json!({
            "user": self.users[user], "nick": null, "avatar": null, "roles": [], "joined_at": "2024-01-01T00:00:00+00:00",
            "premium_since": null, "deaf": false, "mute": false, "flags": 0, "pending": false,
            "communication_disabled_until": null,
        });
        self.members.insert(user.to_owned(), member.clone());
        self.guild_event("GUILD_MEMBER_ADD", member);
    }

    pub fn leave(&mut self, user: &str) -> bool {
        let Some(member) = self.members.remove(user) else { return false };
        self.guild_event("GUILD_MEMBER_REMOVE", json!({ "user": member["user"] }));
        true
    }

    fn change_member(&mut self, user: &str, change: impl FnOnce(&mut Value)) -> Answer {
        let member = self.members.get_mut(user).ok_or(missing(10007, "Unknown Member"))?;
        change(member);
        let member = member.clone();
        self.guild_event("GUILD_MEMBER_UPDATE", member.clone());
        Ok(member)
    }

    pub fn find_role(&self, name: &str) -> Option<String> {
        let name = name.trim_start_matches("<@&").trim_end_matches('>');
        self.roles.iter().find(|(id, role)| *id == name || role["name"] == name).map(|(id, _)| id.clone())
    }

    /// Adds a role above all others.
    pub fn add_role(&mut self, name: &str, permissions: u64) -> String {
        let id = self.next_id();
        let role = role(&id, name, self.roles.len() as u64, permissions);
        self.roles.insert(id.clone(), role.clone());
        self.guild_event("GUILD_ROLE_CREATE", json!({ "role": role }));
        id
    }

    pub fn set_role(&mut self, user: &str, role: &str, has: bool) -> Answer {
        if !self.roles.contains_key(role) {
            return Err(missing(10011, "Unknown Role"));
        }
        self.change_member(user, |member| {
            let roles = member["roles"].as_array_mut().unwrap();
            roles.retain(|other| other != role);
            if has {
                roles.push(role.into());
            }
        })?;
        Ok(Value::Null)
    }

    /// The ID of a text channel, which is made if there is none with this name.
    pub fn channel(&mut self, name: &str) -> String {
        if let Some(id) = self.find_channel(name) {
            return id;
        }
        let name = name.trim_start_matches('#');
        text(&self.add_channel(json!({ "name": name, "type": 0 }))["id"])
    }

    pub fn find_channel(&self, name: &str) -> Option<String> {
        let name = name.trim_start_matches("<#").trim_end_matches('>').trim_start_matches('#');
        let found = self.channels.iter().find(|(id, channel)| *id == name || channel["name"] == name);
        found.map(|(id, _)| id.clone())
    }

    fn add_channel(&mut self, mut channel: Value) -> Value {
        let id = self.next_id();
        channel["id"] = id.clone().into();
        channel["guild_id"] = self.guild.clone().into();
        let position = self.channels.len();
        for (name, value) in [("type", json!(0)), ("position", json!(position)), ("permission_overwrites", json!([]))] {
            if channel[name].is_null() {
                channel[name] = value;
            }
        }
        self.channels.insert(id, channel.clone());
        self.event("CHANNEL_CREATE", channel.clone());
        channel
    }

    /// The channel for direct messages with a user.
    pub fn direct(&mut self, user: &str) -> String {
        let with_user = |channel: &&Value| channel["type"] == 1 && channel["recipients"][0]["id"] == user;
        if let Some(channel) = self.channels.values().find(with_user) {
            return text(&channel["id"]);
        }
        let id = self.next_id();
        let channel = json!({ "id": id, "type": 1, "recipients": [self.users[user]], "last_message_id": null });
        self.channels.insert(id.clone(), channel);
        id
    }

    /// What a member may do in a channel, as Discord calculates it.
    pub fn permissions(&self, user: &str, channel: &str) -> u64 {
        if user == self.owner {
            return u64::MAX >> 11;
        }
        let member = &self.members[user];
        let roles: Vec<_> = member["roles"].as_array().unwrap().iter().map(text).chain([self.guild.clone()]).collect();
        let base = roles
            .iter()
            .filter_map(|role| self.roles.get(role))
            .fold(0, |all, role| all | number(&role["permissions"]));
        if base & ADMINISTRATOR != 0 {
            return u64::MAX >> 11;
        }
        let empty = Vec::new();
        let overwrites = self.channels.get(channel).and_then(|channel| channel["permission_overwrites"].as_array());
        let overwrites = overwrites.unwrap_or(&empty);
        let apply = |base: u64, fits: &dyn Fn(&str) -> bool| {
            let fitting = || overwrites.iter().filter(|overwrite| fits(overwrite["id"].as_str().unwrap_or_default()));
            let deny = fitting().fold(0, |all, overwrite| all | number(&overwrite["deny"]));
            let allow = fitting().fold(0, |all, overwrite| all | number(&overwrite["allow"]));
            base & !deny | allow
        };
        let base = apply(base, &|id| id == self.guild);
        let base = apply(base, &|id| id != self.guild && roles.iter().any(|role| role == id));
        apply(base, &|id| id == user)
    }

    /// Writes a message. `body` is what a bot would send.
    pub fn write(&mut self, channel: &str, author: &str, body: &Value) -> Value {
        let id = self.next_id();
        let content = text(&body["content"]);
        let mentions: Vec<_> = self
            .users
            .iter()
            .filter(|(id, _)| content.contains(&format!("<@{id}>")))
            .map(|(_, user)| user.clone())
            .collect();
        let files = body["attachments"].as_array().cloned().unwrap_or_default();
        let attachments: Vec<_> = files.into_iter().map(|file| {
            let name = text(&file["filename"]);
            json!({ "id": self.next_id(), "filename": name, "size": 1, "url": format!("https://cdn.test/{name}"), "proxy_url": format!("https://cdn.test/{name}"), "description": file["description"] })
        }).collect();
        let list = |name: &str| if body[name].is_array() { body[name].clone() } else { json!([]) };
        let mut message = json!({
            "id": id, "channel_id": channel, "author": self.users[author], "content": content, "type": 0,
            "timestamp": now(), "edited_timestamp": null, "tts": false, "mention_everyone": false, "mentions": mentions,
            "mention_roles": [], "attachments": attachments, "embeds": list("embeds"), "components": list("components"),
            "flags": number(&body["flags"]), "pinned": false, "reactions": [],
        });
        if let Some(reference) = body["message_reference"].as_object() {
            message["type"] = 19.into();
            message["message_reference"] = reference.clone().into();
            message["referenced_message"] =
                self.messages.get(&text(&reference["message_id"])).cloned().unwrap_or_default();
        }
        self.messages.insert(id, message.clone());
        if number(&message["flags"]) & EPHEMERAL == 0 {
            self.event("MESSAGE_CREATE", self.with_guild(message.clone()));
        }
        message
    }

    /// A message as events have it.
    fn with_guild(&self, mut message: Value) -> Value {
        if self.channels.get(&text(&message["channel_id"])).is_some_and(|channel| channel["type"] != 1) {
            message["guild_id"] = self.guild.clone().into();
            if let Some(Value::Object(mut member)) = self.members.get(&text(&message["author"]["id"])).cloned() {
                member.remove("user");
                message["member"] = member.into();
            }
        }
        message
    }

    pub fn edit(&mut self, id: &str, body: &Value) -> Answer {
        let message = self.messages.get_mut(id).ok_or(missing(10008, "Unknown Message"))?;
        for (name, value) in body.as_object().into_iter().flatten() {
            if matches!(name.as_str(), "content" | "embeds" | "components" | "flags" | "attachments") {
                message[name] = match (name.as_str(), value) {
                    ("content", Value::Null) => "".into(),
                    ("embeds" | "components" | "attachments", Value::Null) => json!([]),
                    _ => value.clone(),
                };
            }
        }
        message["edited_timestamp"] = now().into();
        let message = message.clone();
        if number(&message["flags"]) & EPHEMERAL == 0 {
            self.event("MESSAGE_UPDATE", self.with_guild(message.clone()));
        }
        Ok(message)
    }

    pub fn delete(&mut self, id: &str) -> Answer {
        let message = self.messages.remove(id).ok_or(missing(10008, "Unknown Message"))?;
        let message = self.with_guild(message);
        let event = json!({ "id": id, "channel_id": message["channel_id"], "guild_id": message["guild_id"] });
        self.event("MESSAGE_DELETE", event);
        Ok(Value::Null)
    }

    /// Writes down who did something, and tells the bot if it may know.
    pub fn log(&mut self, action: u64, by: &str, target: &str, reason: Option<&str>, options: Value) {
        let entry = json!({
            "id": self.next_id(), "action_type": action, "user_id": by, "target_id": target, "reason": reason,
            "options": options, "changes": [],
        });
        self.audit_log.insert(0, entry.clone());
        self.guild_event("GUILD_AUDIT_LOG_ENTRY_CREATE", entry);
    }

    /// Returns `false` if there is no such user.
    pub fn ban(&mut self, by: &str, user: &str, reason: Option<&str>) -> bool {
        let Some(banned) = self.users.get(user).cloned() else { return false };
        self.bans.insert(user.to_owned(), json!({ "user": banned, "reason": reason }));
        self.leave(user);
        self.guild_event("GUILD_BAN_ADD", json!({ "user": banned }));
        self.log(22, by, user, reason, Value::Null);
        true
    }

    /// Deletes a message of somebody. Discord counts several in one entry, and only reports the first.
    pub fn delete_by(&mut self, by: &str, id: &str) -> Answer {
        let message = self.messages.get(id).cloned().ok_or(missing(10008, "Unknown Message"))?;
        self.delete(id)?;
        let (author, channel) = (text(&message["author"]["id"]), message["channel_id"].clone());
        if author == by || self.channels.get(&text(&channel)).is_some_and(|channel| channel["type"] == 1) {
            return Ok(Value::Null);
        }
        let same = |entry: &&mut Value| {
            entry["action_type"] == 72
                && entry["user_id"] == by
                && entry["target_id"] == *author
                && entry["options"]["channel_id"] == channel
        };
        match self.audit_log.iter_mut().find(same) {
            Some(entry) => entry["options"]["count"] = (number(&entry["options"]["count"]) + 1).to_string().into(),
            None => self.log(72, by, &author, None, json!({ "channel_id": channel, "count": "1" })),
        }
        Ok(Value::Null)
    }

    pub fn react(&mut self, message: &str, user: &str, emoji: &str, add: bool) -> Answer {
        let (name, id) = match emoji.split_once(':') {
            Some((name, id)) => (name, json!(id)),
            None => (emoji, Value::Null),
        };
        let emoji = json!({ "id": id, "name": name });
        let channel = {
            let message = self.messages.get_mut(message).ok_or(missing(10008, "Unknown Message"))?;
            let reactions = message["reactions"].as_array_mut().unwrap();
            let index = reactions.iter().position(|reaction| reaction["emoji"] == emoji);
            let index = index.unwrap_or_else(|| {
                let count = json!({ "burst": 0, "normal": 0 });
                reactions.push(json!({ "emoji": emoji, "count": 0, "count_details": count, "me": false, "me_burst": false, "burst_colors": [] }));
                reactions.len() - 1
            });
            let count = number(&reactions[index]["count"]);
            reactions[index]["count"] = if add { count + 1 } else { count.saturating_sub(1) }.into();
            if user == APPLICATION_ID.to_string() {
                reactions[index]["me"] = add.into();
            }
            reactions.retain(|reaction| reaction["count"] != 0);
            text(&message["channel_id"])
        };
        let mut event = json!({ "user_id": user, "channel_id": channel, "message_id": message, "emoji": emoji, "burst": false, "type": 0 });
        if self.channels.get(&channel).is_some_and(|channel| channel["type"] != 1) {
            event["guild_id"] = self.guild.clone().into();
        }
        self.event(if add { "MESSAGE_REACTION_ADD" } else { "MESSAGE_REACTION_REMOVE" }, event);
        Ok(Value::Null)
    }

    /// Remembers what the bot showed.
    fn show(&mut self, origin: Origin, what: What) {
        self.shown.push(Shown { origin, what });
    }

    /// Answers a request. `None` if this part of Discord is not remembered.
    pub fn answer(&mut self, request: &Received) -> Option<Reply> {
        let body = body_of(request);
        let path = percent_decode(&request.path);
        let parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
        let answer = self.route(request.method.as_str(), &parts, &body, &request.query)?;
        Some(match answer {
            Ok(Value::Null) => Reply::status(204),
            Ok(value) => Reply::json(value),
            Err((status, code, message)) => Reply::status(status).body(json!({ "code": code, "message": message })),
        })
    }

    fn route(&mut self, method: &str, path: &[&str], body: &Value, query: &str) -> Option<Answer> {
        let bot = APPLICATION_ID.to_string();
        Some(match (method, path) {
            ("GET", ["users", id]) if *id != "@me" => {
                self.users.get(*id).cloned().ok_or(missing(10013, "Unknown User"))
            }
            ("POST", ["users", "@me", "channels"]) => {
                let user = text(&body["recipient_id"]);
                if !self.users.contains_key(&user) {
                    return Some(Err(missing(10013, "Unknown User")));
                }
                let id = self.direct(&user);
                Ok(self.channels[&id].clone())
            }
            (_, ["guilds", guild, rest @ ..]) if *guild == self.guild => {
                return self.guild_route(method, rest, body, query);
            }
            (_, ["channels", channel, rest @ ..]) => {
                if !self.channels.contains_key(*channel) {
                    return Some(Err(missing(10003, "Unknown Channel")));
                }
                return self.channel_route(method, channel, rest, body, query);
            }
            (_, ["applications", _, "commands", rest @ ..]) => return self.command_route(method, None, rest, body),
            (_, ["applications", _, "guilds", guild, "commands", rest @ ..]) => {
                return self.command_route(method, Some(guild), rest, body);
            }
            ("POST", ["interactions", _, token, "callback"]) => self.respond(token, body),
            (_, ["webhooks", application, token, rest @ ..]) if **application == bot => {
                return self.follow_up(method, token, rest, body);
            }
            _ => return None,
        })
    }

    fn guild_route(&mut self, method: &str, path: &[&str], body: &Value, query: &str) -> Option<Answer> {
        Some(match (method, path) {
            ("GET", []) => Ok(self.guild_json()),
            ("GET", ["channels"]) => {
                Ok(self.channels.values().filter(|channel| channel["type"] != 1).cloned().collect())
            }
            ("POST", ["channels"]) => Ok(self.add_channel(body.clone())),
            ("GET", ["roles"]) => Ok(self.roles.values().cloned().collect()),
            ("GET", ["roles", id]) => self.roles.get(*id).cloned().ok_or(missing(10011, "Unknown Role")),
            ("POST", ["roles"]) => {
                let id = self.add_role(body["name"].as_str().unwrap_or("new role"), number(&body["permissions"]));
                self.change_role(&id, body)
            }
            ("PATCH", ["roles", id]) => self.change_role(id, body),
            ("DELETE", ["roles", id]) => {
                if self.roles.remove(*id).is_none() {
                    return Some(Err(missing(10011, "Unknown Role")));
                }
                for member in self.members.values_mut() {
                    member["roles"].as_array_mut().unwrap().retain(|role| role != id);
                }
                self.guild_event("GUILD_ROLE_DELETE", json!({ "role_id": id }));
                Ok(Value::Null)
            }
            ("GET", ["members"]) => {
                let after = parameter(query, "after").unwrap_or_default();
                let limit = parameter(query, "limit").and_then(|limit| limit.parse().ok()).unwrap_or(1);
                let later = self.members.iter().filter(|(id, _)| number(&json!(id)) > number(&json!(after)));
                Ok(later.map(|(_, member)| member.clone()).take(limit).collect())
            }
            ("GET", ["members", "search"]) => {
                let start = percent_decode(parameter(query, "query").unwrap_or_default()).to_lowercase();
                let limit = parameter(query, "limit").and_then(|limit| limit.parse().ok()).unwrap_or(1);
                let fits = |member: &&Value| {
                    let names = [&member["nick"], &member["user"]["username"], &member["user"]["global_name"]];
                    names.into_iter().any(|name| text(name).to_lowercase().starts_with(&start))
                };
                Ok(self.members.values().filter(fits).take(limit).cloned().collect())
            }
            ("GET", ["members", id]) => self.members.get(*id).cloned().ok_or(missing(10007, "Unknown Member")),
            ("PATCH", ["members", id]) => {
                self.change_member(if *id == "@me" { "100000000000000001" } else { id }, |member| {
                    for (name, value) in body.as_object().into_iter().flatten() {
                        if matches!(
                            name.as_str(),
                            "nick" | "roles" | "mute" | "deaf" | "communication_disabled_until" | "flags"
                        ) {
                            member[name] = value.clone();
                        }
                    }
                })
            }
            (_, ["members", user, "roles", role]) => self.set_role(user, role, method == "PUT"),
            ("DELETE", ["members", id]) => {
                if self.leave(id) {
                    Ok(Value::Null)
                } else {
                    Err(missing(10007, "Unknown Member"))
                }
            }
            ("GET", ["invites"]) => Ok(self.invites.values().cloned().collect()),
            ("GET", ["audit-logs"]) => Ok(json!({ "audit_log_entries": self.audit_log })),
            ("GET", ["bans"]) => Ok(self.bans.values().cloned().collect()),
            ("GET", ["bans", id]) => self.bans.get(*id).cloned().ok_or(missing(10026, "Unknown Ban")),
            ("GET", ["vanity-url"]) => Err((403, 50001, "Missing Access")),
            ("PUT", ["bans", id]) => {
                let bot = APPLICATION_ID.to_string();
                if self.ban(&bot, id, None) { Ok(Value::Null) } else { Err(missing(10013, "Unknown User")) }
            }
            ("DELETE", ["bans", id]) => match self.bans.remove(*id) {
                Some(ban) => {
                    self.guild_event("GUILD_BAN_REMOVE", json!({ "user": ban["user"] }));
                    Ok(Value::Null)
                }
                None => Err(missing(10026, "Unknown Ban")),
            },
            _ => return None,
        })
    }

    fn change_role(&mut self, id: &str, body: &Value) -> Answer {
        let role = self.roles.get_mut(id).ok_or(missing(10011, "Unknown Role"))?;
        merge(role, body);
        let role = role.clone();
        self.guild_event("GUILD_ROLE_UPDATE", json!({ "role": role }));
        Ok(role)
    }

    fn channel_route(
        &mut self,
        method: &str,
        channel: &str,
        path: &[&str],
        body: &Value,
        query: &str,
    ) -> Option<Answer> {
        let bot = APPLICATION_ID.to_string();
        Some(match (method, path) {
            ("GET", []) => Ok(self.channels[channel].clone()),
            ("PATCH", []) => {
                let found = self.channels.get_mut(channel).unwrap();
                merge(found, body);
                let found = found.clone();
                self.event("CHANNEL_UPDATE", found.clone());
                Ok(found)
            }
            ("DELETE", []) => {
                let removed = self.channels.remove(channel).unwrap();
                self.event("CHANNEL_DELETE", removed.clone());
                Ok(removed)
            }
            ("GET", ["permissions", "member", id]) => {
                Ok(json!({ "permissions": self.permissions(id, channel).to_string() }))
            }
            ("PUT" | "DELETE", ["permissions", id]) => {
                let found = self.channels.get_mut(channel).unwrap();
                let overwrites = found["permission_overwrites"].as_array_mut().unwrap();
                overwrites.retain(|overwrite| overwrite["id"] != *id);
                if method == "PUT" {
                    let mut overwrite = body.clone();
                    overwrite["id"] = (*id).into();
                    overwrites.push(overwrite);
                }
                let found = found.clone();
                self.event("CHANNEL_UPDATE", found);
                Ok(Value::Null)
            }
            ("POST", ["messages"]) => {
                let nonce = (body["enforce_nonce"] == true).then_some(&body["nonce"]);
                if let Some(message) =
                    nonce.and_then(|nonce| self.messages.values().find(|known| known["nonce"] == *nonce))
                {
                    return Some(Ok(message.clone()));
                }
                let message = self.write(channel, &bot, body);
                self.show(Origin::Channel(channel.to_owned()), What::Message(text(&message["id"])));
                Ok(message)
            }
            ("GET", ["messages"]) => {
                let limit = parameter(query, "limit").and_then(|limit| limit.parse().ok()).unwrap_or(50);
                let before = parameter(query, "before").map_or(u64::MAX, |id| number(&json!(id)));
                let after = parameter(query, "after").map_or(0, |id| number(&json!(id)));
                let fits = |message: &&Value| {
                    let id = number(&message["id"]);
                    message["channel_id"] == channel
                        && number(&message["flags"]) & EPHEMERAL == 0
                        && id < before
                        && id > after
                };
                Ok(self.messages.values().rev().filter(fits).take(limit).cloned().collect())
            }
            ("POST", ["messages", "bulk-delete"]) => {
                let ids: Vec<_> = body["messages"].as_array().into_iter().flatten().map(text).collect();
                self.messages.retain(|id, _| !ids.contains(id));
                self.guild_event("MESSAGE_DELETE_BULK", json!({ "ids": ids, "channel_id": channel }));
                Ok(Value::Null)
            }
            ("GET", ["messages", id]) => self.messages.get(*id).cloned().ok_or(missing(10008, "Unknown Message")),
            ("PATCH", ["messages", id]) => {
                let edited = self.edit(id, body);
                if edited.is_ok() {
                    self.show(Origin::Channel(channel.to_owned()), What::Change((*id).to_owned()));
                }
                edited
            }
            ("DELETE", ["messages", id]) => self.delete(id),
            (_, ["messages", id, "reactions", emoji, user]) => {
                self.react(id, if *user == "@me" { &bot } else { user }, emoji, method == "PUT")
            }
            (_, ["messages", "pins", id] | ["pins", id]) => {
                let message = self.messages.get_mut(*id);
                message
                    .map(|message| message["pinned"] = (method == "PUT").into())
                    .ok_or(missing(10008, "Unknown Message"))
                    .map(|()| Value::Null)
            }
            ("POST", ["typing"]) => Ok(Value::Null),
            _ => return None,
        })
    }

    fn command_route(&mut self, method: &str, guild: Option<&str>, path: &[&str], body: &Value) -> Option<Answer> {
        let here = guild.map_or(Value::Null, Value::from);
        let mut with_id = |mut command: Value| {
            command["id"] = self.next_id().into();
            command["guild_id"] = here.clone();
            command
        };
        Some(match (method, path) {
            ("GET", []) => Ok(self.commands.iter().filter(|command| command["guild_id"] == here).cloned().collect()),
            ("PUT", []) => {
                let commands: Vec<_> = body.as_array().into_iter().flatten().cloned().map(with_id).collect();
                self.commands.retain(|command| command["guild_id"] != here);
                self.commands.extend(commands.clone());
                Ok(commands.into())
            }
            ("POST", []) => {
                let command = with_id(body.clone());
                self.commands.retain(|other| (&other["name"], &other["guild_id"]) != (&command["name"], &here));
                self.commands.push(command.clone());
                Ok(command)
            }
            (_, [id]) => {
                let Some(index) = self.commands.iter().position(|command| command["id"] == **id) else {
                    return Some(Err(missing(10063, "Unknown Application Command")));
                };
                match method {
                    "DELETE" => {
                        self.commands.remove(index);
                        Ok(Value::Null)
                    }
                    "PATCH" => {
                        merge(&mut self.commands[index], body);
                        Ok(self.commands[index].clone())
                    }
                    _ => Ok(self.commands[index].clone()),
                }
            }
            _ => return None,
        })
    }

    /// The first answer to an interaction.
    fn respond(&mut self, token: &str, body: &Value) -> Answer {
        let interaction = self.interactions.get(token).cloned().ok_or(missing(10062, "Unknown interaction"))?;
        let origin = Origin::Interaction(interaction.id.clone());
        let answered = |shown: &Shown| shown.origin == origin;
        if self.shown.iter().any(answered) {
            return Err((400, 40060, "Interaction has already been acknowledged."));
        }
        let data = &body["data"];
        let what = match body["type"].as_u64() {
            Some(4) => What::Message(self.private_or_not(token, data)),
            Some(5) => {
                let entry = self.interactions.get_mut(token).unwrap();
                (entry.thinking, entry.private) = (true, number(&data["flags"]) & EPHEMERAL != 0);
                entry.message = None;
                What::Thinking
            }
            Some(6) => What::Nothing,
            Some(7) => {
                let message = interaction.message.ok_or(missing(10008, "Unknown Message"))?;
                self.edit(&message, data)?;
                What::Change(message)
            }
            Some(8) => What::Choices(data["choices"].clone()),
            Some(9) => What::Form(data.clone()),
            _ => What::Nothing,
        };
        self.show(origin, what);
        Ok(Value::Null)
    }

    /// Writes the first answer.
    fn private_or_not(&mut self, token: &str, body: &Value) -> String {
        let interaction = self.interactions.get(token).cloned().unwrap_or_default();
        let id = text(&self.write(&interaction.channel, &APPLICATION_ID.to_string(), body)["id"]);
        if let Some(interaction) = self.interactions.get_mut(token) {
            interaction.message = Some(id.clone());
            interaction.thinking = false;
            self.seen_by.insert(id.clone(), interaction.user.clone());
        }
        id
    }

    fn follow_up(&mut self, method: &str, token: &str, path: &[&str], body: &Value) -> Option<Answer> {
        let Some(interaction) = self.interactions.get(token).cloned() else {
            return Some(Err((401, 50027, "Invalid Webhook Token")));
        };
        let origin = Origin::Interaction(interaction.id.clone());
        let original = interaction.message.clone().unwrap_or_default();
        Some(match (method, path) {
            ("POST", []) => {
                // Discord fills in "thinking" with the first message after it.
                let id = if interaction.thinking {
                    self.private_or_not(token, &private(body, interaction.private))
                } else {
                    let id = text(&self.write(&interaction.channel, &APPLICATION_ID.to_string(), body)["id"]);
                    self.seen_by.insert(id.clone(), interaction.user.clone());
                    id
                };
                self.show(origin, What::Message(id.clone()));
                Ok(self.messages[&id].clone())
            }
            ("PATCH", ["messages", "@original"]) if interaction.thinking => {
                let id = self.private_or_not(token, &private(body, interaction.private));
                self.show(origin, What::Message(id.clone()));
                Ok(self.messages[&id].clone())
            }
            ("DELETE", ["messages", "@original"]) if interaction.thinking => {
                self.interactions.get_mut(token)?.thinking = false;
                Ok(Value::Null)
            }
            (_, ["messages", id]) => {
                let id = if *id == "@original" { original } else { (*id).to_owned() };
                match method {
                    "GET" => self.messages.get(&id).cloned().ok_or(missing(10008, "Unknown Message")),
                    "PATCH" => {
                        let edited = self.edit(&id, body);
                        if edited.is_ok() {
                            self.show(origin, What::Change(id));
                        }
                        edited
                    }
                    "DELETE" => self.delete(&id),
                    _ => return None,
                }
            }
            _ => return None,
        })
    }
}

/// Who sees an answer after "thinking" was decided before it.
fn private(body: &Value, private: bool) -> Value {
    let mut body = body.clone();
    let flags = number(&body["flags"]) & !EPHEMERAL;
    body["flags"] = if private { flags | EPHEMERAL } else { flags }.into();
    body
}

fn role(id: &str, name: &str, position: u64, permissions: u64) -> Value {
    let colors = json!({ "primary_color": 0, "secondary_color": null, "tertiary_color": null });
    json!({
        "id": id, "name": name, "color": 0, "colors": colors, "hoist": false, "position": position,
        "permissions": permissions.to_string(), "managed": false, "mentionable": false, "flags": 0,
    })
}

fn merge(old: &mut Value, new: &Value) {
    for (name, value) in new.as_object().into_iter().flatten() {
        old[name] = value.clone();
    }
}

/// The time as Discord writes it.
fn now() -> String {
    let elapsed = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    written(elapsed)
}

fn written(since_1970: Duration) -> String {
    let seconds = since_1970.as_secs();
    let (days, rest) = ((seconds / 86400) as i64, seconds % 86400);
    // Days to a date, after Howard Hinnant's `civil_from_days`.
    let shifted = days + 719_468;
    let era = shifted / 146_097;
    let of_era = shifted - era * 146_097;
    let year_of_era = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * of_year + 2) / 153;
    let day = of_year - (153 * shifted_month + 2) / 5 + 1;
    let month = if shifted_month < 10 { shifted_month + 3 } else { shifted_month - 9 };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    let (hour, minute, second) = (rest / 3600, rest / 60 % 60, rest % 60);
    format!("{year}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{:03}000+00:00", since_1970.subsec_millis())
}

fn parameter<'a>(query: &'a str, name: &str) -> Option<&'a str> {
    query.split('&').filter_map(|pair| pair.split_once('=')).find(|(key, _)| *key == name).map(|(_, value)| value)
}

fn percent_decode(path: &str) -> String {
    let mut bytes = Vec::with_capacity(path.len());
    let mut rest = path.as_bytes();
    while let [first, after @ ..] = rest {
        let escaped = after.get(..2).and_then(|hex| u8::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok());
        match (first, escaped) {
            (b'%', Some(byte)) => {
                bytes.push(byte);
                rest = &after[2..];
            }
            _ => {
                bytes.push(*first);
                rest = after;
            }
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

/// The JSON of a request, also if it comes with files.
fn body_of(request: &Received) -> Value {
    if let Ok(value) = serde_json::from_slice(&request.body) {
        return value;
    }
    let text = String::from_utf8_lossy(&request.body);
    let part = text.split_once("name=\"payload_json\"").and_then(|(_, rest)| rest.split_once("\r\n\r\n"));
    let json = part.and_then(|(_, rest)| serde_json::Deserializer::from_str(rest).into_iter::<Value>().next()?.ok());
    json.unwrap_or_else(|| Map::new().into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_written_like_discord_does() {
        assert_eq!(written(Duration::from_millis(1_709_210_096_007)), "2024-02-29T12:34:56.007000+00:00");
        assert_eq!(written(Duration::ZERO), "1970-01-01T00:00:00.000000+00:00");
    }

    #[test]
    fn permissions_follow_roles_and_channels() {
        let mut state = State::new();
        let (mia, general) = (state.add_user("mia"), state.channel("general"));
        let kicker = state.add_role("kicker", 2);
        assert_eq!(state.permissions(&mia, &general) & 2, 0);
        state.set_role(&mia, &kicker, true).unwrap();
        assert_eq!(state.permissions(&mia, &general) & 2, 2);
        let overwrite = json!({ "id": kicker, "type": 0, "deny": "2", "allow": "16" });
        state.channels.get_mut(&general).unwrap()["permission_overwrites"] = json!([overwrite]);
        assert_eq!(state.permissions(&mia, &general) & 18, 16);
        assert_ne!(state.permissions(&state.owner, &general) & 2, 0);
    }
}
