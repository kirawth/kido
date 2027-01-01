//! What happens when somebody writes a message, uses a control or sends a form.
//!
//! Every way in starts with a check of the user's ID.

use std::sync::Arc;

use kido::Result;
use kido::client::Client;
use kido::context::BaseContext;
use kido::model::event::{MessageCreate, MessageDelete, MessageUpdate};
use kido::prelude::*;

use crate::audit::{AuditEntry, Outcome};
use crate::console::{Console, Request};
use crate::explore::DEEPEST;
use crate::modes::net;
use crate::session::{LiveView, Place, Session, Shown};
use crate::text::{code_block, difference, escape_fences, truncate, unescape_fences};
use crate::view::{Action, CodeForm, Control, EditForm, PageForm, SendForm, edit_form, plain, render};

/// How long editing a message runs it again.
const EDIT_WINDOW: std::time::Duration = std::time::Duration::from_secs(5 * 60);
/// Largest file that `/gyo` runs.
const LARGEST_FILE: usize = 1024 * 1024;

const NOT_AN_OWNER: &str = "⚠️ Only the owners of this bot can use this.";
const ENDED: &str = "This session has ended. Run it again.";

impl<S: State> Console<S> {
    pub async fn on_message(self: Arc<Self>, client: Client<S>, message: Arc<MessageCreate>) {
        if message.author.bot || message.webhook_id.is_some() {
            return;
        }
        let Some(text) = self.triggered(&client, message.guild_id, &message.content).await else { return };
        if !self.is_owner(client.http(), message.author.id).await {
            self.denied(message.author.id, Some(message.channel_id), message.guild_id);
            if self.may_warn(message.author.id) {
                let warning = plain(NOT_AN_OWNER).reply_to(message.id);
                if let Err(error) = client.http().create_message(message.channel_id, warning).await {
                    tracing::debug!(%error, "could not warn someone who is not an owner");
                }
            }
            return;
        }
        let session = self.sessions.create(
            message.author.id,
            message.channel_id,
            message.guild_id,
            Some(message),
            Place::default(),
        );
        self.run(&client, Request { session, text, action: "run", confirmed: false }).await;
    }

    /// Runs a message again when its author corrects it.
    pub async fn on_edit(self: Arc<Self>, client: Client<S>, message: Arc<MessageUpdate>) {
        let Some(session) = self.sessions.by_trigger(message.id) else { return };
        let Some(text) = self.triggered(&client, message.guild_id, &message.content).await else { return };
        let unchanged = {
            let state = session.state();
            matches!(state.shown, Shown::Running | Shown::Live(_)) || state.raw == text
        };
        // Discord also sends this event when it adds a preview to a link.
        if unchanged || session.created.elapsed() > EDIT_WINDOW || message.author.id != session.owner {
            return;
        }
        if self.is_owner(client.http(), session.owner).await {
            self.run(&client, Request { session, text, action: "edit", confirmed: false }).await;
        }
    }

    pub async fn on_delete(self: Arc<Self>, client: Client<S>, message: Arc<MessageDelete>) {
        if let Some(session) = self.sessions.by_trigger(message.id) {
            self.audit_session(&session, "delete", Outcome::Ok);
            self.delete(client.http(), &session, false).await;
        }
    }

    fn denied(&self, user: UserId, channel: Option<ChannelId>, guild: Option<GuildId>) {
        let mut entry = AuditEntry::new("denied", user);
        (entry.outcome, entry.channel, entry.guild) = (Outcome::Denied, channel, guild);
        self.audit(entry);
    }

    /// Whether the user of an interaction may use the console. Others are told, unless the bot does not want that.
    async fn admits(&self, ctx: &BaseContext<S>) -> Result<bool> {
        let owner = self.is_owner(ctx.http(), ctx.user().id).await;
        if !owner {
            self.denied(ctx.user().id, Some(ctx.channel_id()), ctx.guild_id());
            if self.warnings.is_some() {
                private(ctx, NOT_AN_OWNER).await?;
            }
        }
        Ok(owner)
    }

    /// The session behind a control, if it is still there and belongs to the user.
    async fn session(&self, ctx: &BaseContext<S>, id: &str) -> Result<Option<Arc<Session>>> {
        let session = self.sessions.get(id);
        match &session {
            None => private(ctx, ENDED).await?,
            Some(session) if session.owner != ctx.user().id => {
                self.denied(ctx.user().id, Some(ctx.channel_id()), ctx.guild_id());
                private(ctx, "These controls belong to someone else.").await?;
                return Ok(None);
            }
            Some(session) => session.touch(ctx.interaction()),
        }
        Ok(session)
    }

    fn rendered(&self, session: &Session) -> EditMessage {
        render(session, &session.state(), &self.redactor).into()
    }
}

/// Finds the console of a bot. It is there whenever its handlers are.
fn console<S: State>(ctx: &BaseContext<S>) -> Result<Arc<Console<S>>> {
    Ok(ctx.client().extension::<Arc<Console<S>>>().cloned().ok_or("gyo is not installed")?)
}

/// Answers so that only the user sees it.
async fn private<S>(ctx: &BaseContext<S>, message: impl Into<PrivateAnswer>) -> Result {
    ctx.reply(message.into().0.ephemeral()).await?;
    Ok(())
}

struct PrivateAnswer(CreateMessage);

impl From<&str> for PrivateAnswer {
    fn from(text: &str) -> Self {
        Self(plain(text))
    }
}

impl From<CreateMessage> for PrivateAnswer {
    fn from(message: CreateMessage) -> Self {
        Self(message)
    }
}

impl<S: State> Run<S> for Control {
    async fn run(self, ctx: ComponentContext<S>) -> Result {
        let console = console(&ctx)?;
        if !console.admits(&ctx).await? {
            return Ok(());
        }
        if console.sessions.get(&self.session).is_none() {
            // These two make sense without knowing what the message shows.
            match self.action {
                Action::Close => return ctx.update(EditMessage::new().clear_components()).await,
                Action::Delete => {
                    ctx.defer_update().await?;
                    if let Some(message) = ctx.message() {
                        ctx.http().delete_message(message.channel_id, message.id).await?;
                    }
                    return Ok(());
                }
                _ => {}
            }
        }
        match console.session(&ctx, &self.session).await? {
            Some(session) => use_control(&console, &ctx, session, self.action).await,
            None => Ok(()),
        }
    }
}

async fn use_control<S: State>(
    console: &Arc<Console<S>>,
    ctx: &ComponentContext<S>,
    session: Arc<Session>,
    action: Action,
) -> Result {
    let audit = |action| console.audit_session(&session, action, Outcome::Ok);
    let redactor = &console.redactor;
    match action {
        Action::FirstPage | Action::PreviousPage | Action::NextPage | Action::LastPage => {
            {
                let mut state = session.state();
                let last = state.pages.len() - 1;
                state.page = match action {
                    Action::FirstPage => 0,
                    Action::PreviousPage => state.page.saturating_sub(1),
                    Action::NextPage => (state.page + 1).min(last),
                    _ => last,
                };
            }
            ctx.update(console.rendered(&session)).await
        }
        Action::AskPage => ctx.open(PageForm::form(session.id.clone())).await,
        Action::Edit => ctx.open(edit_form(&session, redactor)).await,
        Action::Send => ctx.open(SendForm::form(session.id.clone())).await,
        Action::Rerun | Action::Confirm => {
            let confirmed = action == Action::Confirm;
            ctx.defer_update().await?;
            let Some(text) = session.take_input(confirmed) else {
                console.show(ctx.http(), &session).await;
                return Ok(());
            };
            let action = if confirmed { "confirm" } else { "rerun" };
            console.run(ctx.client(), Request { session, text, action, confirmed }).await;
            Ok(())
        }
        Action::Cancel => {
            console.audit_session(&session, "cancel", Outcome::Unconfirmed);
            console.sessions.end(&session);
            let mode = redactor.redact(&session.state().mode).into_owned();
            ctx.update(plain(&format!("-# ✖️ cancelled · {mode}"))).await
        }
        Action::File => {
            audit("file");
            let (name, output) = {
                let state = session.state();
                let kind = if state.language.is_empty() { "txt" } else { &state.language };
                (redactor.redact(&format!("gyo-{}.{kind}", state.mode)).into_owned(), state.output.clone())
            };
            private(ctx, CreateMessage::new().file(File::new(name, output))).await
        }
        Action::Raw => {
            audit("raw");
            let page = {
                let state = session.state();
                unescape_fences(state.pages.get(state.page).map(String::as_str).unwrap_or_default())
            };
            private(ctx, if page.trim().is_empty() { "(nothing)" } else { &page }).await
        }
        Action::Compare => {
            audit("diff");
            let difference = {
                let state = session.state();
                difference(state.previous.as_deref().unwrap_or_default(), &state.output)
            };
            let text = truncate(&escape_fences(&difference.text), 1900);
            let counts = format!("-# +{} −{}", difference.added, difference.removed);
            private(ctx, plain(&format!("{}\n{counts}", code_block(&text, "diff")))).await
        }
        Action::Delete => {
            audit("delete");
            ctx.defer_update().await?;
            console.delete(ctx.http(), &session, true).await;
            Ok(())
        }
        Action::Close => {
            audit("close");
            console.sessions.end(&session);
            ctx.update(EditMessage::new().clear_components()).await
        }
        Action::Keep => {
            {
                let mut state = session.state();
                state.pinned = !state.pinned;
            }
            audit("keep");
            ctx.update(console.rendered(&session)).await
        }
        Action::Stop => {
            audit("stop");
            session.stop();
            ctx.defer_update().await
        }
        Action::Pause | Action::Resume => {
            session.state().paused = action == Action::Pause;
            session.refresh_live(redactor);
            ctx.update(console.rendered(&session)).await
        }
        Action::Open | Action::Depth | Action::Back | Action::Home => {
            let picked = ctx.values::<String>().into_iter().next().unwrap_or_default();
            if !look_into(&session, action, &picked) {
                return private(ctx, "That is no longer there.").await;
            }
            session.state().show_value(redactor);
            ctx.update(console.rendered(&session)).await
        }
    }
}

/// Moves through a value. Returns whether there is something at that place.
fn look_into(session: &Session, action: Action, picked: &str) -> bool {
    let mut state = session.state();
    match (action, picked) {
        (Action::Open, "previous") => {
            state.keys = state.keys.saturating_sub(1);
            return true;
        }
        (Action::Open, "next") => {
            let entries = state.open_value().map_or(0, |value| crate::explore::entries(value).len());
            state.keys = (state.keys + 1).min(entries.div_ceil(crate::view::KEYS).saturating_sub(1));
            return true;
        }
        (Action::Open, key) => {
            let index = key.strip_prefix('k').and_then(|index| index.parse::<usize>().ok());
            let step = state
                .open_value()
                .zip(index)
                .and_then(|(value, index)| crate::explore::entries(value).into_iter().nth(index).map(|(step, _)| step));
            let Some(step) = step else { return false };
            state.path.push(step);
        }
        (Action::Depth, depth) => {
            let Ok(depth) = depth.parse::<u8>() else { return false };
            state.depth = depth.min(DEEPEST);
        }
        (Action::Back, _) => drop(state.path.pop()),
        _ => state.path.clear(),
    }
    (state.page, state.keys) = (0, 0);
    true
}

impl<S: State> Run<S> for PageForm {
    async fn run(self, ctx: ModalContext<S>) -> Result {
        let console = console(&ctx)?;
        if !console.admits(&ctx).await? {
            return Ok(());
        }
        let Some(session) = console.session(&ctx, &self.session).await? else { return Ok(()) };
        let Ok(page) = self.page.trim().parse::<usize>() else {
            return private(&ctx, "That is not a number.").await;
        };
        {
            let mut state = session.state();
            state.page = page.saturating_sub(1).min(state.pages.len() - 1);
        }
        ctx.update(console.rendered(&session)).await
    }
}

impl<S: State> Run<S> for EditForm {
    async fn run(self, ctx: ModalContext<S>) -> Result {
        let console = console(&ctx)?;
        if !console.admits(&ctx).await? {
            return Ok(());
        }
        let Some(session) = console.session(&ctx, &self.session).await? else { return Ok(()) };
        ctx.defer_update().await?;
        // After `--`, nothing in the code is read as a flag.
        let text = format!("{} -- {}", session.state().mode, self.code);
        console.run(ctx.client(), Request { session, text, action: "edit", confirmed: false }).await;
        Ok(())
    }
}

impl<S: State> Run<S> for SendForm {
    async fn run(self, ctx: ModalContext<S>) -> Result {
        let console = console(&ctx)?;
        if !console.admits(&ctx).await? {
            return Ok(());
        }
        let Some(session) = console.session(&ctx, &self.session).await? else { return Ok(()) };
        let sent = {
            let state = session.state();
            let text = self.text.unwrap_or_default() + "\n";
            matches!(&state.shown, Shown::Live(LiveView { input: Some(input), .. }) if input.send(text).is_ok())
        };
        if !sent {
            return private(&ctx, "The command is no longer running.").await;
        }
        console.audit_session(&session, "send", Outcome::Ok);
        ctx.defer_update().await
    }
}

/// Open the developer console
#[derive(Command)]
#[command(name = "gyo", permissions = Permissions::ADMINISTRATOR, contexts(Guild, BotDm))]
pub(crate) struct Open {
    /// What to run, eval if left out
    #[option(autocomplete = ModeNames)]
    mode: Option<String>,
    /// Whether only you see the answer, yes if left out
    private: Option<bool>,
}

impl<S: State> Run<S> for Open {
    async fn run(self, ctx: Context<S>) -> Result {
        let console = console(&ctx)?;
        if !console.admits(&ctx).await? {
            return Ok(());
        }
        let name = self.mode.as_deref().unwrap_or("eval");
        let Some(mode) = console.modes.get(name) else {
            return private(&ctx, "There is no such mode.").await;
        };
        // The name goes into a custom ID, which every member of the channel's guild could read.
        if console.redactor.redact(&mode.name) != mode.name {
            return private(&ctx, "The name of this mode has a secret in it. Run it with a message.").await;
        }
        let mut form = CodeForm::form(mode.name.clone(), self.private.unwrap_or(true));
        form.title = format!("Gyo · {}", mode.name);
        ctx.open(form).await
    }
}

pub(crate) struct ModeNames;

impl<S: State> Autocomplete<S> for ModeNames {
    async fn suggest(ctx: &AutocompleteContext<S>, input: &str) -> Result<Vec<CommandChoice>> {
        let console = console(ctx)?;
        if !console.is_owner(ctx.http(), ctx.user().id).await {
            return Ok(Vec::new());
        }
        let input = input.to_lowercase();
        let hide = |text: &str| console.redactor.redact(text).into_owned();
        let modes = console.modes.list().filter(|mode| mode.name.contains(&input) && hide(&mode.name) == mode.name);
        let choice = |name: &str, description: &str| {
            CommandChoice::new(truncate(&hide(&format!("{name} · {description}")), 100), name)
        };
        Ok(modes.take(25).map(|mode| choice(&mode.name, &mode.description)).collect())
    }
}

impl<S: State> Run<S> for CodeForm {
    async fn run(self, ctx: ModalContext<S>) -> Result {
        let console = console(&ctx)?;
        if !console.admits(&ctx).await? {
            return Ok(());
        }
        let Some(mode) = console.modes.get(&self.mode).map(|mode| mode.name.clone()) else {
            return private(&ctx, "There is no such mode.").await;
        };
        if self.private {
            ctx.defer_ephemeral().await?;
        } else {
            ctx.defer().await?;
        }
        let code = match (self.code, self.file) {
            (Some(code), _) => code,
            (None, None) => String::new(),
            (None, Some(file)) => match net::text_file(&file.url, LARGEST_FILE).await {
                Ok(code) => code,
                Err(error) => {
                    ctx.reply(plain(&console.redactor.redact(&error.to_string()))).await?;
                    return Ok(());
                }
            },
        };
        let place = ctx.interaction().map(|interaction| Place::answer(interaction, self.private)).unwrap_or_default();
        let session = console.sessions.create(ctx.user().id, ctx.channel_id(), ctx.guild_id(), None, place);
        let text = format!("{mode} -- {code}");
        console.run(ctx.client(), Request { session, text, action: "run", confirmed: false }).await;
        Ok(())
    }
}
