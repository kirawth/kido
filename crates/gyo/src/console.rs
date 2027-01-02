//! Runs modes and keeps their replies up to date.

use std::collections::HashMap;
use std::panic::AssertUnwindSafe;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use futures_util::FutureExt;
use kido::client::Client;
use kido::http::{Http, HttpError};
use kido::model::{CreateMessage, EditMessage, GuildId, UserId};
use tokio::task::JoinHandle;
use tokio::time::{Instant, sleep};

use crate::audit::{AuditEntry, Outcome};
use crate::mode::{Cancel, Editor, ModeContext, Modes, Output, describe};
use crate::redact::Redactor;
use crate::session::{Place, Session, Sessions, Shown};
use crate::{lock, parse, remote, view};

/// Shortest time between two edits of a live message. Discord allows about five edits in five seconds.
const EDIT_INTERVAL: Duration = Duration::from_millis(1200);
/// How long the list of owners is used before Discord is asked again.
const OWNERS_LIFETIME: Duration = Duration::from_secs(10 * 60);
/// Time until the next question after one that failed.
const OWNERS_RETRY: Duration = Duration::from_secs(60);
/// Shortest time between two answers to messages of a user who is not let in.
const WARNING_INTERVAL: Duration = Duration::from_secs(30);
const SWEEP_INTERVAL: Duration = Duration::from_secs(30);

pub(crate) type AuditHook = Box<dyn Fn(&AuditEntry) + Send + Sync>;

/// Input that a bot wants confirmed: the reason, and what decides from the mode and the input.
pub(crate) type Rule = (&'static str, Box<dyn Fn(&str, &str) -> bool + Send + Sync>);

pub(crate) struct Console<S> {
    pub modes: Modes<S>,
    pub redactor: Redactor,
    pub sessions: Sessions,
    pub owners: Vec<UserId>,
    /// Those who own the application. `None` if they are not wanted.
    pub application_owners: Option<Mutex<ApplicationOwners>>,
    /// Whether that includes the members of a team, and not only its owner.
    pub team_members: bool,
    /// When users who are not let in were last told so in a channel. `None` if they are not told.
    pub warnings: Option<Mutex<HashMap<UserId, Instant>>>,
    pub prefixes: Vec<String>,
    pub rules: Vec<Rule>,
    pub audit: Option<AuditHook>,
    /// What a message can start with. Known once the bot has started.
    pub triggers: OnceLock<Vec<String>>,
    pub sweeper: OnceLock<Sweeper>,
    /// What runs here for other processes of the bot, by ID.
    pub remote_runs: Mutex<HashMap<String, Cancel>>,
}

#[derive(Default)]
pub(crate) struct ApplicationOwners {
    ids: Vec<UserId>,
    /// When to ask again. `None` before the first time.
    until: Option<Instant>,
}

/// The task that ends old sessions. It stops together with the console.
pub(crate) struct Sweeper(JoinHandle<()>);

impl Drop for Sweeper {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// Something to run.
pub(crate) struct Request {
    pub session: Arc<Session>,
    /// What was typed after the trigger.
    pub text: String,
    /// Name for the audit log.
    pub action: &'static str,
    pub confirmed: bool,
}

impl<S: Send + Sync + 'static> Console<S> {
    /// Gets ready once the bot has started.
    pub fn start(self: &Arc<Self>, client: &Client<S>) {
        let prefixes = self.prefixes.iter().chain(client.prefixes()).map(String::as_str);
        // A second start is not possible, because the builder is gone after the first one.
        let _ = self.triggers.set(parse::triggers(prefixes, client.user_id()));
        // The task must not keep the console alive, which is what stops the task.
        let (console, http) = (Arc::downgrade(self), client.http().clone());
        let sweep = tokio::spawn(async move {
            loop {
                sleep(SWEEP_INTERVAL).await;
                let Some(console) = console.upgrade() else { return };
                for session in console.sessions.end_expired() {
                    console.remove_controls(&http, &session).await;
                }
            }
        });
        let _ = self.sweeper.set(Sweeper(sweep));
    }

    /// Whether someone may use the console. Only user IDs count, and any doubt means no.
    pub async fn is_owner(&self, http: &Http, user: UserId) -> bool {
        if self.owners.contains(&user) {
            return true;
        }
        let Some(owners) = &self.application_owners else { return false };
        {
            let mut owners = lock(owners);
            if owners.until.is_some_and(|until| until > Instant::now()) {
                return owners.ids.contains(&user);
            }
            // One question at a time is enough. Until it is answered, the old answer counts.
            owners.until = Some(Instant::now() + OWNERS_RETRY);
        }
        let asked = http.get_my_application().await;
        let mut owners = lock(owners);
        match asked {
            Ok(application) => {
                owners.ids = match &application.team {
                    Some(team) if !self.team_members => vec![team.owner_user_id],
                    _ => application.owners(),
                };
                owners.until = Some(Instant::now() + OWNERS_LIFETIME);
            }
            Err(error) => {
                tracing::warn!(%error, "could not ask who owns the application, so nobody but the configured owners may use gyo");
                owners.ids.clear();
            }
        }
        owners.ids.contains(&user)
    }

    /// Whether to answer a message of a user who is not let in. Remembers that it was answered.
    pub fn may_warn(&self, user: UserId) -> bool {
        let Some(warnings) = &self.warnings else { return false };
        let mut warnings = lock(warnings);
        warnings.retain(|_, warned| warned.elapsed() < WARNING_INTERVAL);
        warnings.insert(user, Instant::now()).is_none()
    }

    pub fn audit(&self, entry: AuditEntry) {
        let AuditEntry { action, user, outcome, .. } = &entry;
        match outcome {
            // Anyone can cause these, so they must not fill the log.
            Outcome::Denied => tracing::debug!(action, %user, "refused to use gyo"),
            _ => tracing::info!(action, %user, mode = entry.mode, ?outcome, "gyo was used"),
        }
        if let Some(audit) = &self.audit {
            audit(&entry);
        }
    }

    pub fn audit_session(&self, session: &Session, action: &'static str, outcome: Outcome) {
        self.audit(self.entry(session, action, outcome));
    }

    fn entry(&self, session: &Session, action: &'static str, outcome: Outcome) -> AuditEntry {
        let state = session.state();
        let mut entry = AuditEntry::new(action, session.owner);
        entry.outcome = outcome;
        entry.channel = Some(session.channel);
        entry.guild = session.guild;
        entry.session = Some(session.id.clone());
        entry.mode = Some(state.mode.clone());
        entry.input_length = state.input.body.len();
        entry
    }

    /// The text after a trigger. `None` if the message is not for the console.
    pub async fn triggered(&self, client: &Client<S>, guild: Option<GuildId>, content: &str) -> Option<String> {
        if let Some(text) = parse::after_trigger(content, self.triggers.get()?) {
            return Some(text.to_owned());
        }
        if !parse::may_be_trigger(content) {
            return None;
        }
        // The guild may have prefixes of its own.
        let prefixes = client.prefixes_in(guild).await;
        let triggers = parse::triggers(prefixes.iter().map(String::as_str), client.user_id());
        parse::after_trigger(content, &triggers).map(str::to_owned)
    }

    /// Runs a mode and shows what it does.
    pub async fn run(self: &Arc<Self>, client: &Client<S>, request: Request) {
        let Request { session, text, action, confirmed } = request;
        let mut input = parse::input(&text, |word| Some(self.modes.get(word)?.name.clone()));
        let name = match &input.mode {
            Some(name) => name.clone(),
            None if input.body.is_empty() => view::SUMMARY.to_owned(),
            // Without `eval`, the help says that there is no such mode.
            None => if self.modes.get("eval").is_some() { "eval" } else { "help" }.to_owned(),
        };
        let Some(mode) = self.modes.get(&name) else { return };
        input.mode = Some(name);

        let (body, flags) = (input.body.clone(), input.flags.clone());
        let cancel = session.begin(text, &mode.name, mode.once, input);
        if !confirmed && !flags.is_on("yes") {
            let known = parse::risk(&mode.name, &body);
            let own = || self.rules.iter().find(|(_, applies)| applies(&mode.name, &body)).map(|(reason, _)| *reason);
            if let Some(reason) = known.or_else(own) {
                session.ask(reason);
                self.show(client.http(), &session).await;
                self.audit_session(&session, action, Outcome::Unconfirmed);
                return;
            }
        }

        let editor = Arc::new(Editor::default());
        let context = ModeContext {
            console: self.clone(),
            client: client.clone(),
            session: session.clone(),
            input: body,
            flags,
            cancel: cancel.clone(),
            editor: editor.clone(),
        };
        let started = Instant::now();
        let run = async {
            let result = async {
                let result = match remote::Target::of(&context.flags) {
                    Some(target) => remote::ask(context, &mode.name, target).await,
                    None => (mode.run)(context).await,
                };
                editor.finished.cancel();
                result
            };
            let follow = self.follow(client.http(), &session, &editor);
            tokio::join!(result, follow, stop_with_bot(client, &cancel, &editor.finished)).0
        };
        // The mode and its live text belong to the bot. A panic in them should not leave a reply that runs
        // forever.
        let result = AssertUnwindSafe(run).catch_unwind().await;
        let result = result.unwrap_or_else(|_| Err("the mode panicked".into()));
        let output = result.unwrap_or_else(|error| Output::code(describe(&error)).failed());
        let Some(outcome) = session.finish(&cancel, output, &self.redactor) else { return };
        let mut entry = self.entry(&session, action, outcome);
        entry.duration = Some(started.elapsed());
        self.audit(entry);
        self.show(client.http(), &session).await;
    }

    /// Edits a live message whenever it has changed. An edit that has begun is always finished, so that
    /// it cannot arrive after the last one.
    async fn follow(&self, http: &Http, session: &Session, editor: &Editor) {
        loop {
            tokio::select! {
                () = editor.finished.cancelled() => return,
                () = editor.changed.notified() => {}
            }
            session.refresh_live(&self.redactor);
            self.show(http, session).await;
            tokio::select! {
                () = editor.finished.cancelled() => return,
                () = sleep(EDIT_INTERVAL) => {}
            }
        }
    }

    /// Sends the reply of a session or brings it up to date.
    pub async fn show(&self, http: &Http, session: &Session) {
        let (message, place) = {
            let state = session.state();
            (view::render(session, &state, &self.redactor), state.place.clone())
        };
        if let Err(error) = self.send(http, session, message, place).await {
            tracing::warn!(%error, "could not show the output");
        }
    }

    async fn send(
        &self,
        http: &Http,
        session: &Session,
        message: CreateMessage,
        place: Place,
    ) -> Result<(), HttpError> {
        let by_token = place.private || place.message.is_none();
        if let Some((webhook, token)) = place.token().filter(|_| by_token) {
            let sent = http.update_original_webhook_message(webhook, token, message).await?;
            session.state().place.message = Some(sent.id);
        } else if place.private {
            tracing::debug!("a private reply can no longer be changed");
        } else if let Some(reply) = place.message {
            http.update_message(session.channel, reply, message).await?;
        } else {
            let message = match &session.trigger {
                Some(trigger) => message.reply_to(trigger.id),
                None => message,
            };
            let sent = http.create_message(session.channel, message).await?;
            let ended = {
                let mut state = session.state();
                state.place.message = Some(sent.id);
                state.is_ended()
            };
            if ended {
                // The trigger was deleted while this was on its way.
                http.delete_message(session.channel, sent.id).await?;
            }
        }
        Ok(())
    }

    /// Takes the controls off a reply whose session has ended.
    async fn remove_controls(&self, http: &Http, session: &Session) {
        let place = {
            let state = session.state();
            if matches!(state.shown, Shown::Markdown) {
                return;
            }
            state.place.clone()
        };
        let edit = EditMessage::new().clear_components();
        let result = match (place.message, place.token()) {
            (_, Some((webhook, token))) if place.private => {
                http.update_original_webhook_message(webhook, token, edit).await
            }
            (Some(message), _) if !place.private => http.update_message(session.channel, message, edit).await,
            _ => return,
        };
        if let Err(error) = result {
            tracing::debug!(%error, "could not remove the controls of an old reply");
        }
    }

    /// Stops a session and deletes its reply and, if asked, the message that started it.
    pub async fn delete(&self, http: &Http, session: &Session, with_trigger: bool) {
        self.sessions.end(session);
        let place = session.state().place.clone();
        let reply = async {
            match (place.message, place.token()) {
                (_, Some((webhook, token))) if place.private => {
                    http.delete_original_webhook_message(webhook, token).await
                }
                (Some(message), _) => http.delete_message(session.channel, message).await,
                _ => Ok(()),
            }
        };
        let trigger = async {
            match session.trigger.as_ref().filter(|_| with_trigger) {
                Some(trigger) => http.delete_message(session.channel, trigger.id).await,
                None => Ok(()),
            }
        };
        let (reply, trigger) = tokio::join!(reply, trigger);
        for result in [reply, trigger] {
            if let Err(error) = result {
                tracing::debug!(%error, "could not delete a message");
            }
        }
    }
}

/// Ends a run when the bot stops, because shutting down does not wait long.
async fn stop_with_bot<S: Send + Sync + 'static>(client: &Client<S>, cancel: &Cancel, finished: &Cancel) {
    tokio::select! {
        () = client.stopping() => cancel.cancel(),
        () = finished.cancelled() => {}
    }
}
