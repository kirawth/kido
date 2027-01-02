//! A Discord that remembers, with users who type commands and click buttons.

mod picture;
mod slash;
mod state;
mod window;

use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use serde_json::{Map, Value, json};
use tokio::sync::watch;

use crate::gateway::recorded;
use crate::sessions::Play;
use crate::{APPLICATION_ID, FakeDiscord, Reply, Rest, Sessions};
use state::{EPHEMERAL, Interaction, Origin, Shown, State, What};
pub use window::Window;

/// How long a user waits for the bot before the test fails.
const PATIENCE: Duration = Duration::from_secs(10);

/// A Discord with one server, for testing a bot from the outside.
///
/// Connect a bot with [`token`](Self::token) and [`url`](Self::url). What the bot does changes the server as it
/// would on Discord: roles, members, bans, channels and messages. Events reach the bot if it has the intent for
/// them. Limits and the bot's own permissions are not checked, and parts of Discord that are not listed here
/// answer with an empty success.
pub struct TestDiscord {
    world: Arc<World>,
    sessions: Arc<Sessions>,
}

struct World {
    state: Mutex<State>,
    /// Changes whenever the bot has done something.
    changed: watch::Sender<u64>,
    fake: Arc<FakeDiscord>,
}

impl World {
    fn lock(&self) -> MutexGuard<'_, State> {
        // What Discord would not allow is a panic, which the browser window only shows.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl TestDiscord {
    /// Starts a server with the channel "general" and the user "owner", to whom it belongs.
    pub async fn start() -> Self {
        let fake = Arc::new(FakeDiscord::start().await);
        let mut state = State::new();
        let developer = state.add_user("developer");
        let mut application = fake.application();
        application["owner"] = state.users[&developer].clone();
        fake.rest.always("GET", "/applications/@me", Reply::json(application));
        let world = Arc::new(World { state: Mutex::new(state), changed: watch::Sender::new(0), fake: fake.clone() });

        let (greeted, asked) = (world.clone(), world.clone());
        let play = Play {
            greet: Box::new(move |identify| {
                let mut state = greeted.lock();
                state.intents = identify["d"]["intents"].as_u64().unwrap_or_default();
                state.take_events();
                if state.intents & 1 == 0 { Vec::new() } else { vec![state.guild_create()] }
            }),
            command: Box::new(move |payload| asked.gateway_command(payload)),
        };
        let sessions = Arc::new(fake.run_play(1, play).await);
        let (answering, events) = (Arc::downgrade(&world), Arc::downgrade(&sessions));
        fake.rest.respond(move |request| {
            let (world, sessions) = (answering.upgrade()?, events.upgrade()?);
            let reply = world.lock().answer(request);
            send_events(&world, &sessions);
            reply
        });
        Self { world, sessions }
    }

    /// The same server.
    fn again(&self) -> Self {
        Self { world: self.world.clone(), sessions: self.sessions.clone() }
    }

    /// A token for the bot. It is not a real one.
    pub fn token(&self) -> &'static str {
        "test.token"
    }

    /// Where the bot sends its requests, for `ClientBuilder::api_url`.
    pub fn url(&self) -> &str {
        self.world.fake.rest.url()
    }

    /// The server behind this, for requests that need a special answer.
    pub fn rest(&self) -> &Rest {
        &self.world.fake.rest
    }

    /// A member of the server, who joins if there is nobody with this name. "owner" owns the server, and
    /// "developer" owns the bot.
    pub fn user(&self, name: &str) -> User<'_> {
        let (id, channel) = self.change(|state| (state.add_user(name), state.channel("general")));
        User { discord: self, id, channel, in_guild: true }
    }

    /// Makes a role and returns its ID. `permissions` are the bits that Discord uses.
    pub fn role(&self, name: &str, permissions: u64) -> String {
        self.change(|state| state.find_role(name).unwrap_or_else(|| state.add_role(name, permissions)))
    }

    /// The ID of a text channel, which is made if there is none with this name.
    pub fn channel(&self, name: &str) -> String {
        self.change(|state| state.channel(name))
    }

    /// The ID of the server.
    pub fn guild_id(&self) -> String {
        self.world.lock().guild.clone()
    }

    /// Whether somebody is in the server.
    pub fn is_member(&self, name: &str) -> bool {
        let state = self.world.lock();
        state.find_user(name).is_some_and(|id| state.members.contains_key(&id))
    }

    /// Whether somebody is banned.
    pub fn is_banned(&self, name: &str) -> bool {
        let state = self.world.lock();
        state.find_user(name).is_some_and(|id| state.bans.contains_key(&id))
    }

    /// The member as Discord would describe them.
    pub fn member(&self, name: &str) -> Option<Value> {
        let state = self.world.lock();
        state.members.get(&state.find_user(name)?).cloned()
    }

    /// The names of somebody's roles.
    pub fn roles_of(&self, name: &str) -> Vec<String> {
        let member = self.member(name).unwrap_or_else(|| panic!("{name} is not in the server"));
        let state = self.world.lock();
        let names = member["roles"].as_array().into_iter().flatten().filter_map(|id| state.roles.get(id.as_str()?));
        names.filter_map(|role| role["name"].as_str().map(str::to_owned)).collect()
    }

    /// The messages of a channel that everybody sees, oldest first.
    pub fn messages(&self, channel: &str) -> Vec<Value> {
        let state = self.world.lock();
        let channel = state.find_channel(channel).unwrap_or_else(|| panic!("there is no channel `{channel}`"));
        let visible =
            |message: &&Value| message["channel_id"] == *channel && state::number(&message["flags"]) & EPHEMERAL == 0;
        state.messages.values().filter(visible).cloned().collect()
    }

    /// The direct messages between the bot and somebody, oldest first.
    pub fn direct_messages(&self, name: &str) -> Vec<Value> {
        let id = self.user(name).id;
        let channel = self.change(|state| state.direct(&id));
        self.messages(&channel)
    }

    /// Sends any event to the bot, such as one that nothing else here causes.
    pub async fn event(&self, name: &str, data: Value) {
        self.connected().await;
        self.change(|state| state.event(name, data));
    }

    /// Sends what a `Recorder` of Kido has written to the bot, and returns what the bot showed, as
    /// [pictures](Answer::picture).
    ///
    /// The first server of the recording becomes the one here. Channels and messages are made up when they turn up, so
    /// the bot can answer. After a command, a click or a form, this waits until the bot has answered, for 5 seconds at
    /// most.
    pub async fn play(&self, recording: &str) -> Vec<String> {
        self.connected().await;
        let from = self.world.lock().shown.len();
        let guild = recorded(recording).find_map(|(name, data)| {
            let key = if name.starts_with("GUILD_CREATE") { "id" } else { "guild_id" };
            data[key].as_str().map(str::to_owned)
        });
        let recording = match guild {
            Some(guild) => recording.replace(&guild, &self.guild_id()),
            None => recording.to_owned(),
        };
        for (name, data) in recorded(&recording) {
            let origin = self.change(|state| state.play(&name, data));
            let Some(origin) = origin else { continue };
            let answered = async {
                let mut changed = self.world.changed.subscribe();
                while !self
                    .world
                    .lock()
                    .shown
                    .iter()
                    .any(|shown| shown.origin == origin && !matches!(shown.what, What::Thinking))
                {
                    let _ = tokio::time::timeout(Duration::from_millis(20), changed.changed()).await;
                }
            };
            let _ = tokio::time::timeout(Duration::from_secs(5), answered).await;
        }
        // What was said without an interaction has no end, so this waits for silence.
        let mut count = usize::MAX;
        while std::mem::replace(&mut count, self.world.lock().shown.len()) != count {
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
        let state = self.world.lock();
        let pictures = state.shown.iter().skip(from).filter_map(|shown| match &shown.what {
            What::Message(id) | What::Change(id) => Some(picture::draw(state.messages.get(id)?)),
            What::Form(form) => Some(picture::draw(form)),
            _ => None,
        });
        pictures.collect()
    }

    /// Answers the next requests with an error, such as 500, whatever they are.
    pub fn fail(&self, status: u16, times: usize) {
        for _ in 0..times {
            let error = json!({ "code": 0, "message": "made to fail" });
            self.rest().next(Reply::status(status).body(error));
        }
    }

    /// Tells the bot to wait, at its next request.
    pub fn limit(&self, wait: Duration) {
        let (seconds, body) =
            (wait.as_secs_f64(), json!({ "message": "You are being rate limited.", "global": false }));
        let mut body = body;
        body["retry_after"] = seconds.into();
        self.rest()
            .next(Reply::status(429).header("retry-after", seconds).header("x-ratelimit-scope", "user").body(body));
    }

    /// Cuts the connection of the next requests without an answer.
    pub fn hang_up(&self, times: usize) {
        for _ in 0..times {
            self.rest().next(Reply::hang_up());
        }
    }

    /// Takes this long for every answer from now on.
    pub fn slow_down(&self, delay: Duration) {
        self.rest().slow_down(delay);
    }

    /// Closes the connection for events, and waits until the bot is back. It gets what it missed.
    pub async fn disconnect(&self) {
        self.connected().await;
        let before = self.sessions.record().resumes.len();
        self.sessions.disconnect();
        self.until("the bot to come back", |_| (self.sessions.record().resumes.len() > before).then_some(())).await;
    }

    /// Waits until the bot gets events. Users do that on their own.
    pub async fn connected(&self) {
        self.until("the bot to connect", |_| (self.sessions.connected() > 0).then_some(())).await;
    }

    /// Waits until something is true, for effects that no answer tells about.
    pub async fn eventually(&self, what: &str, is_true: impl Fn(&Self) -> bool) {
        self.until(what, |_| is_true(self).then_some(())).await;
    }

    fn change<T>(&self, change: impl FnOnce(&mut State) -> T) -> T {
        let result = change(&mut self.world.lock());
        send_events(&self.world, &self.sessions);
        result
    }

    /// Looks again each time the bot did something, and now and then for what this does not hear of.
    async fn until<T>(&self, what: &str, look: impl Fn(&World) -> Option<T>) -> T {
        let mut changed = self.world.changed.subscribe();
        let waiting = async {
            loop {
                if let Some(found) = look(&self.world) {
                    return found;
                }
                let _ = tokio::time::timeout(Duration::from_millis(20), changed.changed()).await;
            }
        };
        tokio::time::timeout(PATIENCE, waiting).await.unwrap_or_else(|_| panic!("waited {PATIENCE:?} for {what}"))
    }
}

fn send_events(world: &World, sessions: &Sessions) {
    let events = world.lock().take_events();
    for (name, data) in events {
        sessions.try_dispatch(0, &name, data);
    }
    world.changed.send_modify(|count| *count += 1);
}

impl World {
    /// What the bot sent over the gateway.
    fn gateway_command(&self, payload: &Value) -> Vec<(String, Value)> {
        if payload["op"] != 8 {
            return Vec::new();
        }
        let state = self.lock();
        let wanted = &payload["d"];
        let ids: Vec<&str> = match &wanted["user_ids"] {
            Value::String(id) => vec![id],
            ids => ids.as_array().into_iter().flatten().filter_map(Value::as_str).collect(),
        };
        let query = wanted["query"].as_str().unwrap_or_default();
        let fits = |id: &str, member: &Value| {
            let by_name = || member["user"]["username"].as_str().is_some_and(|name| name.starts_with(query));
            if ids.is_empty() { by_name() } else { ids.contains(&id) }
        };
        let members: Vec<_> =
            state.members.iter().filter(|(id, member)| fits(id, member)).map(|(_, member)| member.clone()).collect();
        let chunk = json!({ "guild_id": state.guild, "members": members, "chunk_index": 0, "chunk_count": 1, "nonce": wanted["nonce"] });
        vec![("GUILD_MEMBERS_CHUNK".into(), chunk)]
    }
}

/// Somebody in the test server.
#[derive(Clone)]
pub struct User<'a> {
    discord: &'a TestDiscord,
    /// Their ID.
    pub id: String,
    channel: String,
    in_guild: bool,
}

impl<'a> User<'a> {
    /// The same user in another channel, which is made if it does not exist.
    #[must_use]
    pub fn in_channel(mut self, name: &str) -> Self {
        self.channel = self.discord.channel(name);
        self.in_guild = true;
        self
    }

    /// The same user in the direct messages with the bot.
    #[must_use]
    pub fn in_dm(mut self) -> Self {
        self.channel = self.discord.change(|state| state.direct(&self.id));
        self.in_guild = false;
        self
    }

    /// Gives the user a role, which is made without permissions if it does not exist.
    #[must_use]
    pub fn with_role(self, name: &str) -> Self {
        let role = self.discord.role(name, 0);
        self.discord.change(|state| state.set_role(&self.id, &role, true)).unwrap();
        self
    }

    /// Runs a slash command, typed as in Discord: `/ban user:tom reason:too loud`. Returns the first answer.
    ///
    /// Panics if Discord would not let the user send this, and if the bot does not answer.
    pub async fn slash(&self, line: &str) -> Answer<'a> {
        let name = line.trim_start_matches('/').split(' ').next().unwrap_or_default();
        self.know(name, 1).await;
        assert!(
            self.can_see(name),
            "Discord does not show /{name} to this user here. It needs permissions or another place"
        );
        let data = self.discord.change(|state| slash::slash(state, line, false));
        self.act(2, data, None, line).await
    }

    /// Whether Discord shows a command to this user. The command has to be registered.
    pub fn can_see(&self, command: &str) -> bool {
        let state = self.discord.world.lock();
        let found = state.commands.iter().find(|other| other["name"] == command.trim_start_matches('/'));
        let permissions = if self.in_guild { state.permissions(&self.id, &self.channel) } else { u64::MAX };
        found.is_some_and(|command| slash::is_shown(command, permissions, self.in_guild))
    }

    /// What the bot suggests for the last option in this line, by name.
    pub async fn types(&self, line: &str) -> Vec<String> {
        let name = line.trim_start_matches('/').split(' ').next().unwrap_or_default();
        self.know(name, 1).await;
        let data = self.discord.change(|state| slash::slash(state, line, true));
        let answer = self.act(4, data, None, line).await;
        let What::Choices(choices) = &answer.shown.what else { panic!("no suggestions for {line}") };
        let names = choices.as_array().into_iter().flatten().filter_map(|choice| choice["name"].as_str());
        names.map(str::to_owned).collect()
    }

    /// Runs a command from the menu of a user.
    pub async fn on_user(&self, command: &str, name: &str) -> Answer<'a> {
        let found = self.know(command, 2).await;
        let data = self.discord.change(|state| {
            let mut resolved = Map::new();
            let target = slash::pick(state, 6, "the user", name, &mut resolved);
            json!({ "id": found["id"], "name": command, "type": 2, "target_id": target, "resolved": resolved })
        });
        self.act(2, data, None, command).await
    }

    /// Runs a command from the menu of a message, by the ID of the message.
    pub async fn on_message(&self, command: &str, message: &str) -> Answer<'a> {
        let found = self.know(command, 3).await;
        let target = self.discord.world.lock().messages.get(message).cloned().expect("no such message");
        let resolved = json!({ "messages": { message: target } });
        let data = json!({ "id": found["id"], "name": command, "type": 3, "target_id": message, "resolved": resolved });
        self.act(2, data, None, command).await
    }

    /// The ID of the user, such as for a mention.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Writes a message and returns its ID, without waiting for the bot.
    pub async fn writes(&self, text: &str) -> String {
        self.write(json!({ "content": text })).await
    }

    async fn write(&self, body: Value) -> String {
        self.discord.connected().await;
        let message = self.discord.change(|state| state.write(&self.channel, &self.id, &body));
        message["id"].as_str().unwrap().to_owned()
    }

    /// Writes a message, such as a prefix command, and waits for what the bot sends to the channel.
    pub async fn say(&self, text: &str) -> Answer<'a> {
        self.ask(text, json!({ "content": text })).await
    }

    /// Like [`say`](Self::say), in reply to a message.
    pub async fn replies(&self, message: &str, text: &str) -> Answer<'a> {
        let reference = json!({ "message_id": message, "channel_id": self.channel });
        self.ask(text, json!({ "content": text, "message_reference": reference })).await
    }

    async fn ask(&self, text: &str, body: Value) -> Answer<'a> {
        self.discord.connected().await;
        let (from, intents) = {
            let state = self.discord.world.lock();
            (state.shown.len(), state.intents)
        };
        let needed = if self.in_guild { (1 << 9) | (1 << 15) } else { 1 << 12 };
        assert!(
            intents & needed == needed,
            "the bot cannot read `{text}`. It needs the intents {}",
            if self.in_guild { "GUILD_MESSAGES and MESSAGE_CONTENT" } else { "DIRECT_MESSAGES" }
        );
        self.write(body).await;
        self.answer(Origin::Channel(self.channel.clone()), from, text).await
    }

    /// Edits a message, and waits for nothing.
    pub async fn edits(&self, message: &str, text: &str) {
        self.discord.connected().await;
        self.discord.change(|state| state.edit(message, &json!({ "content": text }))).expect("no such message");
    }

    /// Deletes a message. For one of somebody else, the audit log says who did it.
    pub async fn deletes(&self, message: &str) {
        self.discord.connected().await;
        self.discord.change(|state| state.delete_by(&self.id, message)).expect("no such message");
    }

    /// Bans another user, who leaves. The audit log says who did it and why.
    pub async fn bans(&self, name: &str, reason: &str) {
        self.discord.connected().await;
        let banned = self.discord.change(|state| {
            let user = state.find_user(name)?;
            state.ban(&self.id, &user, Some(reason)).then_some(())
        });
        assert!(banned.is_some(), "there is no user `{name}`");
    }

    /// Makes an invite and returns its code.
    pub async fn invites(&self, max_uses: u32) -> String {
        self.discord.connected().await;
        self.discord.change(|state| {
            let code = format!("code{}", state.next_id());
            let invite = json!({
                "code": code, "inviter": state.users[&self.id], "uses": 0, "max_uses": max_uses, "max_age": 0,
                "temporary": false, "created_at": "2024-01-01T00:00:00+00:00", "channel_id": self.channel,
                "guild_id": state.guild,
            });
            state.invites.insert(code.clone(), invite.clone());
            state.event("INVITE_CREATE", invite);
            code
        })
    }

    /// Leaves the server.
    pub async fn leaves(&self) {
        self.discord.connected().await;
        self.discord.change(|state| state.leave(&self.id));
    }

    /// Joins the server again with an invite, which is deleted after its last use.
    pub async fn joins_with(&self, code: &str) {
        self.discord.connected().await;
        self.discord.change(|state| {
            let invite = state.invites.get_mut(code).expect("no such invite");
            let uses = state::number(&invite["uses"]) + 1;
            invite["uses"] = uses.into();
            if state::number(&invite["max_uses"]) == uses {
                state.invites.remove(code);
                let gone = json!({ "code": code, "channel_id": self.channel, "guild_id": state.guild });
                state.event("INVITE_DELETE", gone);
            }
            state.join(&self.id);
        });
    }

    /// Makes this user a bot.
    pub fn as_bot(self) -> Self {
        self.discord.world.lock().users.get_mut(&self.id).expect("known")["bot"] = true.into();
        self
    }

    /// Adds a reaction to a message. The emoji is a character or `name:id`.
    pub async fn reacts(&self, message: &str, emoji: &str) {
        self.discord.connected().await;
        self.discord.change(|state| state.react(message, &self.id, emoji, true)).expect("no such message");
    }

    /// Clicks a button, by its label, emoji or custom ID.
    pub async fn click(&self, answer: &Answer<'_>, button: &str) -> Answer<'a> {
        let message = answer.json();
        let found = self.component(&message, button, |kind| matches!(kind, 2 | 26));
        assert!(found["url"].is_null(), "`{button}` is a link, which the bot hears nothing about");
        let data = json!({ "custom_id": found["custom_id"], "component_type": found["type"] });
        self.act(3, data, Some(&message), button).await
    }

    /// Picks from a menu, which is found by its placeholder or custom ID. Options go by their label, and users,
    /// roles and channels by their name.
    pub async fn select(&self, answer: &Answer<'_>, menu: &str, picks: &[&str]) -> Answer<'a> {
        let message = answer.json();
        let found = self.component(&message, menu, |kind| matches!(kind, 3 | 5..=8));
        let (values, resolved) = self.discord.change(|state| picked(state, &found, menu, picks));
        let data = json!({ "custom_id": found["custom_id"], "component_type": found["type"], "values": values, "resolved": resolved });
        self.act(3, data, Some(&message), menu).await
    }

    /// Fills in a form and sends it. Inputs go by their label or custom ID. Several picks are separated by commas.
    pub async fn submit(&self, form: &Answer<'_>, inputs: &[(&str, &str)]) -> Answer<'a> {
        let What::Form(modal) = &form.shown.what else { panic!("this is not a form:\n{}", form.picture()) };
        let fields =
            || modal["components"].as_array().into_iter().flatten().filter(|field| !field["component"].is_null());
        for (name, _) in inputs {
            let known = fields().any(|field| field["label"] == *name || field["component"]["custom_id"] == *name);
            assert!(known, "the form has no input `{name}`:\n{}", form.picture());
        }
        let (mut resolved, mut components) = (json!({}), Vec::new());
        for field in fields() {
            let input = &field["component"];
            let typed = inputs.iter().find(|(name, _)| field["label"] == *name || input["custom_id"] == *name);
            let typed = typed.map(|(_, typed)| *typed).or(input["value"].as_str());
            let required = input["required"].as_bool().unwrap_or(input["type"] != 23);
            assert!(typed.is_some() || !required, "the form needs `{}`", field["label"].as_str().unwrap_or_default());
            let mut sent = json!({ "type": input["type"], "custom_id": input["custom_id"] });
            let picks: Vec<_> = typed
                .into_iter()
                .flat_map(|typed| typed.split(','))
                .map(str::trim)
                .filter(|pick| !pick.is_empty())
                .collect();
            match input["type"].as_u64() {
                Some(23) => sent["value"] = (typed == Some("true")).into(),
                Some(3 | 5..=8 | 19 | 21 | 22) => {
                    let (values, found) = self
                        .discord
                        .change(|state| picked(state, input, field["label"].as_str().unwrap_or_default(), &picks));
                    for (place, entries) in found.as_object().into_iter().flatten() {
                        for (id, entry) in entries.as_object().into_iter().flatten() {
                            resolved[place][id] = entry.clone();
                        }
                    }
                    if input["type"] == 21 { sent["value"] = values[0].clone() } else { sent["values"] = values }
                }
                Some(28) => {
                    sent["value"] =
                        typed.and_then(|typed| u32::from_str_radix(typed.trim_start_matches('#'), 16).ok()).into()
                }
                _ => sent["value"] = typed.unwrap_or_default().into(),
            }
            components.push(json!({ "type": 18, "component": sent }));
        }
        let data = json!({ "custom_id": modal["custom_id"], "components": components, "resolved": resolved });
        let message = form.source.clone();
        self.act(5, data, message.as_ref(), "the form").await
    }

    fn component(&self, message: &Value, name: &str, fits: impl Fn(u64) -> bool) -> Value {
        let mut found = Vec::new();
        collect(message, &mut found);
        let wanted = |component: &&Value| {
            let named =
                [&component["label"], &component["placeholder"], &component["custom_id"], &component["emoji"]["name"]];
            component["type"].as_u64().is_some_and(&fits) && named.iter().any(|text| **text == name)
        };
        let found = found
            .into_iter()
            .find(wanted)
            .unwrap_or_else(|| panic!("there is no `{name}` here:\n{}", picture::draw(message)));
        assert!(found["disabled"] != true, "`{name}` is switched off:\n{}", picture::draw(message));
        found.clone()
    }

    /// Waits until a command is registered.
    async fn know(&self, name: &str, kind: u64) -> Value {
        // If it never comes, the error about the unknown command says more.
        let mut changed = self.discord.world.changed.subscribe();
        let waiting = async {
            loop {
                if let Some(command) = slash::find(&self.discord.world.lock(), name, kind) {
                    return command;
                }
                let _ = tokio::time::timeout(Duration::from_millis(20), changed.changed()).await;
            }
        };
        let found = tokio::time::timeout(PATIENCE / 5, waiting).await;
        found.unwrap_or_else(|_| {
            let state = self.discord.world.lock();
            let known: Vec<_> = state.commands.iter().filter_map(|command| command["name"].as_str()).collect();
            let known = known.join(", ");
            drop(state);
            panic!("the bot has not registered a command `{name}`, only: {known}")
        })
    }

    /// Sends an interaction and waits for the answer.
    async fn act(&self, kind: u64, data: Value, message: Option<&Value>, what: &str) -> Answer<'a> {
        self.discord.connected().await;
        let (id, from) = self.discord.change(|state| {
            let id = state.next_id();
            let token = format!("token-{id}");
            let bot = APPLICATION_ID.to_string();
            let mut interaction = json!({
                "id": id, "application_id": bot, "type": kind, "token": token, "version": 1, "channel_id": self.channel,
                "channel": state.channels[&self.channel], "locale": "en-US", "data": data, "entitlements": [],
                "attachment_size_limit": 10_485_760, "authorizing_integration_owners": { "0": state.guild },
                "context": if self.in_guild { 0 } else { 1 },
            });
            if self.in_guild {
                let mut member = state.members.get(&self.id).cloned().expect("this user is not in the server");
                member["permissions"] = state.permissions(&self.id, &self.channel).to_string().into();
                interaction["member"] = member;
                interaction["guild_id"] = state.guild.clone().into();
                interaction["guild_locale"] = "en-US".into();
                interaction["app_permissions"] = state.permissions(&bot, &self.channel).to_string().into();
            } else {
                interaction["user"] = state.users[&self.id].clone();
                interaction["app_permissions"] = u64::MAX.to_string().into();
            }
            if let Some(message) = message {
                interaction["message"] = message.clone();
            }
            let message = message.and_then(|message| message["id"].as_str().map(str::to_owned));
            let entry = Interaction {
                id: id.clone(),
                user: self.id.clone(),
                channel: self.channel.clone(),
                message,
                ..Interaction::default()
            };
            state.interactions.insert(token, entry);
            state.event("INTERACTION_CREATE", interaction);
            (id, state.shown.len())
        });
        let mut answer = self.answer(Origin::Interaction(id), from, what).await;
        answer.source = message.cloned();
        answer
    }

    async fn answer(&self, origin: Origin, from: usize, what: &str) -> Answer<'a> {
        let what = format!("an answer to `{what}`");
        let quiet = tokio::time::Instant::now() + Duration::from_secs(5);
        let (index, shown) = self
            .discord
            .until(&what, |world| {
                let state = world.lock();
                let mut later = state.shown.iter().enumerate().skip(from).filter(|(_, shown)| shown.origin == origin);
                let visible = later.clone().find(|(_, shown)| !matches!(shown.what, What::Thinking | What::Nothing));
                // A click may end without anything to see.
                let nothing = || {
                    later.find(|(_, shown)| shown.what == What::Nothing).filter(|_| tokio::time::Instant::now() > quiet)
                };
                visible.or_else(nothing).map(|(index, shown)| (index, shown.clone()))
            })
            .await;
        Answer { user: self.clone(), index, shown, source: None }
    }
}

/// Everything in a message that has a type.
fn collect<'v>(value: &'v Value, found: &mut Vec<&'v Value>) {
    match value {
        Value::Object(entries) => {
            if entries.contains_key("type") {
                found.push(value);
            }
            let inner = ["components", "component", "accessory", "items", "groups"];
            inner.iter().filter_map(|name| entries.get(*name)).for_each(|value| collect(value, found));
        }
        Value::Array(values) => values.iter().for_each(|value| collect(value, found)),
        _ => {}
    }
}

/// The values of what was picked in a menu, and what Discord sends along.
fn picked(state: &mut State, menu: &Value, name: &str, picks: &[&str]) -> (Value, Value) {
    let mut resolved = Map::new();
    let kind = match menu["type"].as_u64() {
        Some(5) => 6,
        Some(6) => 8,
        Some(7) => 9,
        Some(8) => 7,
        Some(19) => 11,
        _ => 0,
    };
    let options = menu["options"].as_array().cloned().unwrap_or_default();
    let values: Vec<Value> = picks
        .iter()
        .map(|pick| {
            if kind != 0 {
                return slash::pick(state, kind, name, pick, &mut resolved).into();
            }
            let option = options.iter().find(|option| option["label"] == *pick || option["value"] == *pick);
            let labels: Vec<_> = options.iter().filter_map(|option| option["label"].as_str()).collect();
            option.unwrap_or_else(|| panic!("`{name}` has the options {labels:?}, not `{pick}`"))["value"].clone()
        })
        .collect();
    (values.into(), resolved.into())
}

/// What the bot showed a user.
pub struct Answer<'a> {
    user: User<'a>,
    index: usize,
    shown: Shown,
    /// The message that the button or form belongs to.
    source: Option<Value>,
}

impl<'a> Answer<'a> {
    /// The message as it is now, or the form, as JSON.
    pub fn json(&self) -> Value {
        match &self.shown.what {
            What::Message(id) | What::Change(id) => {
                let message = self.user.discord.world.lock().messages.get(id).cloned();
                message.unwrap_or_else(|| panic!("the message was deleted"))
            }
            What::Form(form) => form.clone(),
            What::Choices(choices) => choices.clone(),
            What::Thinking | What::Nothing => Value::Null,
        }
    }

    /// The ID of the message.
    pub fn id(&self) -> String {
        self.json()["id"].as_str().expect("this is not a message").to_owned()
    }

    /// Everything that can be read, with buttons as `[label]`.
    pub fn picture(&self) -> String {
        picture::draw(&self.json())
    }

    /// Whether only the user sees it.
    pub fn is_private(&self) -> bool {
        state::number(&self.json()["flags"]) & EPHEMERAL != 0
    }

    /// Whether a form opened.
    pub fn is_form(&self) -> bool {
        matches!(self.shown.what, What::Form(_))
    }

    /// Fails the test unless this text can be read somewhere in the answer.
    #[track_caller]
    pub fn expect_reply(&self, text: &str) -> &Self {
        let picture = self.picture();
        assert!(picture.contains(text), "expected `{text}`, but the bot showed:\n{picture}");
        self
    }

    /// Fails the test if the answer looks different than in the file `tests/pictures/<name>.txt`.
    ///
    /// Run the test with `KIDO_PICTURES=overwrite` to write the file, and look at it before you keep it.
    #[track_caller]
    pub fn expect_picture(&self, name: &str) -> &Self {
        let root = std::env::var("CARGO_MANIFEST_DIR").unwrap_or_else(|_| ".".into());
        let path = Path::new(&root).join("tests/pictures").join(format!("{name}.txt"));
        let picture = self.picture() + "\n";
        if std::env::var("KIDO_PICTURES").is_ok_and(|value| value == "overwrite") {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, picture).unwrap();
            return self;
        }
        let before = std::fs::read_to_string(&path).map(|text| text.replace("\r\n", "\n"));
        let before = before.unwrap_or_else(|_| {
            panic!("there is no {}. Run the test with KIDO_PICTURES=overwrite to write it:\n{picture}", path.display())
        });
        assert!(before == picture, "{} looks different. Before:\n{before}\nNow:\n{picture}", path.display());
        self
    }

    /// What the bot shows next for the same command, click or channel.
    pub async fn next(&self) -> Answer<'a> {
        let mut next = self.user.answer(self.shown.origin.clone(), self.index + 1, "the same again").await;
        next.source.clone_from(&self.source);
        next
    }

    /// Clicks a button of this message. See [`User::click`].
    pub async fn click(&self, button: &str) -> Answer<'a> {
        self.user.click(self, button).await
    }

    /// Picks from a menu of this message. See [`User::select`].
    pub async fn select(&self, menu: &str, picks: &[&str]) -> Answer<'a> {
        self.user.select(self, menu, picks).await
    }

    /// Fills in and sends this form. See [`User::submit`].
    pub async fn submit(&self, inputs: &[(&str, &str)]) -> Answer<'a> {
        self.user.submit(self, inputs).await
    }
}
