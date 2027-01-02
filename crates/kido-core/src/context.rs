//! What handlers get besides their input.

use std::any::{Any, TypeId};
use std::convert::Infallible;
use std::fmt;
use std::marker::PhantomData;
use std::ops::Deref;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::time::sleep;

use crate::access;
use crate::cache::Caches;
use crate::client::{Client, Earlier, Ending};
use crate::command::{Autocomplete, CommandInfo, Options};
use crate::component::{Component, SelectValue, Sign, Signed};
use crate::cooldown::{self, Taken};
use crate::denied::Denied;
use crate::handler::{State, kind};
use crate::http::Http;
use crate::middleware::{Flow, Middleware};
use crate::model::component::{ActionRow, AnyComponent, Button};
use crate::model::event::{InteractionCreate, MessageCreate};
use crate::model::*;
use crate::reply::{Phase, Place, Reply, Responder};
use crate::signature;
use crate::stash::Stashed;
use crate::text;
use crate::{Error, Result};

/// The context of a command. `S` is the bot's state, `M` the middleware of the command.
///
/// It dereferences to [`BaseContext`], which has most of the methods.
pub struct Context<S, M: Middleware<S> = (), K = kind::Command> {
    base: BaseContext<S>,
    output: M::Output,
    kind: PhantomData<fn() -> K>,
}

impl<S, M: Middleware<S>, K> fmt::Debug for Context<S, M, K> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Context").field("base", &self.base).finish_non_exhaustive()
    }
}

/// The context of a component.
pub type ComponentContext<S, M = ()> = Context<S, M, kind::Component>;
/// The context of a submitted modal.
pub type ModalContext<S, M = ()> = Context<S, M, kind::Modal>;

impl<S, M: Middleware<S>, K> Context<S, M, K> {
    pub(crate) fn new(base: BaseContext<S>, output: M::Output) -> Self {
        Self { base, output, kind: PhantomData }
    }

    /// What the middleware returned.
    pub fn middleware(&self) -> &M::Output {
        &self.output
    }

    /// The part that is the same for every handler. It is cheap to clone and can be sent to other tasks.
    pub fn base(&self) -> &BaseContext<S> {
        &self.base
    }
}

impl<S, M: Middleware<S>, K> Deref for Context<S, M, K> {
    type Target = BaseContext<S>;

    fn deref(&self) -> &BaseContext<S> {
        &self.base
    }
}

/// The context every handler and middleware shares.
pub struct BaseContext<S>(pub(crate) Arc<Call<S>>);

impl<S> Clone for BaseContext<S> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<S> AsRef<Http> for BaseContext<S> {
    fn as_ref(&self) -> &Http {
        self.http()
    }
}

impl<S, M: Middleware<S>, K> AsRef<Http> for Context<S, M, K> {
    fn as_ref(&self) -> &Http {
        self.http()
    }
}

impl<S> fmt::Debug for BaseContext<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BaseContext").field("name", &self.0.name).finish_non_exhaustive()
    }
}

pub(crate) struct Call<S> {
    pub client: Client<S>,
    pub origin: Origin,
    pub name: Box<str>,
    pub responder: Responder,
    /// The command with its options, if they had to be looked up first.
    pub filled: OnceLock<Box<CommandData>>,
    /// What middleware returned, by the handler it belongs to.
    outputs: Mutex<Vec<(TypeId, Box<dyn Any + Send>)>>,
    /// Refusals that nobody hears about while several checks are tried, for each [`Any`](crate::middleware::Any)
    /// or [`Not`](crate::middleware::Not) that is running.
    trials: Mutex<Vec<Option<Denied>>>,
    /// Whether a prefix command said that only the user may see its answers.
    pub alone: AtomicBool,
    /// Whether a prefix command works on an answer that was announced with "typing".
    pub typing: AtomicBool,
    /// The answers to the same message before it was edited.
    earlier: Mutex<Earlier>,
    /// How far the handler got.
    pub progress: AtomicU8,
    /// Whether the handler wants to answer late on its own.
    pub never_defer: AtomicBool,
    /// Uses of cooldowns that are given back unless the handler runs.
    uses: Mutex<Vec<Taken>>,
}

impl<S> Call<S> {
    pub fn earlier(&self) -> MutexGuard<'_, Earlier> {
        self.earlier.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

pub(crate) enum Origin {
    Interaction(Arc<InteractionCreate>),
    /// A prefix command, in the form of a slash command.
    Message {
        prefix: Box<str>,
        message: Arc<MessageCreate>,
        /// The chosen subcommand, without options.
        chosen: Box<CommandData>,
    },
}

impl<S> BaseContext<S> {
    pub(crate) fn new(client: Client<S>, origin: Origin, name: Box<str>) -> Self {
        Self(Arc::new(Call {
            client,
            origin,
            name,
            responder: Responder::default(),
            filled: OnceLock::new(),
            outputs: Mutex::default(),
            uses: Mutex::default(),
            trials: Mutex::default(),
            alone: AtomicBool::new(false),
            typing: AtomicBool::new(false),
            earlier: Mutex::default(),
            progress: AtomicU8::new(Ending::Stopped as u8),
            never_defer: AtomicBool::new(false),
        }))
    }

    /// The bot.
    pub fn client(&self) -> &Client<S> {
        &self.0.client
    }

    /// The bot's state.
    pub fn state(&self) -> &S {
        self.0.client.state()
    }

    /// What the bot keeps, from [`ClientBuilder::cache`](crate::client::ClientBuilder::cache).
    pub fn cache(&self) -> &Caches {
        self.0.client.cache()
    }

    /// The REST client.
    pub fn http(&self) -> &Http {
        self.0.client.http()
    }

    /// What runs: the full command name such as `ticket close`, or the pattern of the custom ID.
    pub fn name(&self) -> &str {
        &self.0.name
    }

    /// The command that runs, or its subcommand. `None` for components and modals.
    pub fn command(&self) -> Option<&CommandInfo> {
        let (kind, name) = match &self.0.origin {
            Origin::Interaction(interaction) => match &interaction.data {
                InteractionData::Command(data) | InteractionData::Autocomplete(data) => (data.kind, &data.name),
                _ => return None,
            },
            Origin::Message { chosen, .. } => (chosen.kind, &chosen.name),
        };
        self.client().shared().routes.command(kind, name)?.find(self.name())
    }

    /// The interaction. `None` for prefix commands.
    pub fn interaction(&self) -> Option<&Interaction> {
        match &self.0.origin {
            Origin::Interaction(interaction) => Some(interaction),
            Origin::Message { .. } => None,
        }
    }

    /// Whether this only asks for suggestions while the user types. Middleware runs then too, so that nobody
    /// gets suggestions for a command they may not use. Whoever stops here sees an empty list.
    pub fn is_autocomplete(&self) -> bool {
        self.interaction().is_some_and(|interaction| matches!(interaction.data, InteractionData::Autocomplete(_)))
    }

    /// The message with a prefix command. `None` for interactions.
    pub fn command_message(&self) -> Option<&Message> {
        match &self.0.origin {
            Origin::Interaction(_) => None,
            Origin::Message { message, .. } => Some(message),
        }
    }

    /// What the message with a prefix command started with. Empty if it needed no prefix, and `None` for
    /// interactions.
    pub fn prefix(&self) -> Option<&str> {
        match &self.0.origin {
            Origin::Interaction(_) => None,
            Origin::Message { prefix, .. } => Some(prefix),
        }
    }

    /// Who used the command or component.
    pub fn user(&self) -> &User {
        match &self.0.origin {
            Origin::Interaction(interaction) => {
                interaction.user().expect("interactions without a user are not dispatched")
            }
            Origin::Message { message, .. } => &message.author,
        }
    }

    /// The user's member data. `None` outside guilds.
    pub fn member(&self) -> Option<&Member> {
        match &self.0.origin {
            Origin::Interaction(interaction) => interaction.member.as_ref(),
            Origin::Message { message, .. } => message.member.as_ref(),
        }
    }

    /// The guild. `None` in direct messages.
    pub fn guild_id(&self) -> Option<GuildId> {
        match &self.0.origin {
            Origin::Interaction(interaction) => interaction.guild_id,
            Origin::Message { message, .. } => message.guild_id,
        }
    }

    /// The channel.
    pub fn channel_id(&self) -> ChannelId {
        match &self.0.origin {
            Origin::Interaction(interaction) => interaction.channel_id.unwrap_or_default(),
            Origin::Message { message, .. } => message.channel_id,
        }
    }

    /// The user's permissions in this channel. Empty outside guilds.
    ///
    /// Interactions carry them. For a prefix command, they come from the cache, and from Discord if something
    /// is missing there. See [`Caching::keep_permissions`](crate::cache::Caching::keep_permissions).
    pub async fn permissions(&self) -> Result<Permissions> {
        match &self.0.origin {
            Origin::Interaction(interaction) => {
                Ok(interaction.member.as_ref().and_then(|member| member.permissions).unwrap_or_default())
            }
            Origin::Message { message, .. } => match message.guild_id {
                Some(guild) => {
                    let (user, member) = (message.author.id, message.member.as_ref());
                    Ok(access::permissions(self.client(), guild, message.channel_id, user, member).await?)
                }
                None => Ok(Permissions::empty()),
            },
        }
    }

    /// The bot's permissions in this channel. Empty outside guilds.
    ///
    /// Like those of the user, they come with interactions, and from the cache or Discord for a prefix command.
    pub async fn bot_permissions(&self) -> Result<Permissions> {
        match (&self.0.origin, self.guild_id()) {
            (_, None) => Ok(Permissions::empty()),
            (Origin::Interaction(interaction), _) => Ok(interaction.app_permissions),
            (Origin::Message { message, .. }, Some(guild)) => {
                Ok(self.client().permissions(guild, message.channel_id, self.client().user_id()).await?)
            }
        }
    }

    /// Whether the user stands above somebody else here, so that they may kick, ban or time them out. See
    /// [`Client::can_moderate`]. Always `false` outside guilds.
    pub async fn can_moderate(&self, target: UserId) -> Result<bool> {
        self.outranks((self.user().id, self.member()), target).await
    }

    /// Whether the bot stands above somebody here. Discord refuses its actions otherwise.
    pub async fn bot_can_moderate(&self, target: UserId) -> Result<bool> {
        self.outranks((self.client().user_id(), None), target).await
    }

    async fn outranks(&self, actor: access::Person<'_>, target: UserId) -> Result<bool> {
        let Some(guild) = self.guild_id() else { return Ok(false) };
        // Somebody picked in an option is already here.
        let options = self.options().ok();
        let member = options.and_then(|options| options.resolved.members.get(&target));
        Ok(access::can_moderate(self.client(), guild, actor, (target, member)).await?)
    }

    /// The user's language, if Discord sent it.
    pub fn locale(&self) -> Option<&Locale> {
        self.interaction()?.locale.as_ref()
    }

    /// The languages to answer in, the best one first: what [`ClientBuilder::language`] says, the user's, and the
    /// server's. Discord only sends the last two with interactions. For prefix commands, the server's is known if the
    /// bot keeps [`Guild`] in its cache.
    ///
    /// [`ClientBuilder::language`]: crate::client::ClientBuilder::language
    pub async fn languages(&self) -> Vec<Locale> {
        let mut languages = Vec::new();
        if let Some(choose) = &self.client().shared().language {
            languages.extend(choose(self.clone()).await);
        }
        match (self.interaction(), self.guild_id()) {
            (Some(interaction), _) => {
                languages.extend(interaction.locale.iter().chain(&interaction.guild_locale).cloned());
            }
            (None, Some(guild)) => {
                languages.extend(self.cache().find::<Guild>(guild).await.map(|guild| guild.preferred_locale.clone()));
            }
            (None, None) => {}
        }
        languages
    }

    /// Answers the user.
    ///
    /// The first call responds to the interaction, or fills in the answer after a [`defer`](Self::defer).
    /// Later calls send further messages.
    ///
    /// A prefix command gets a reply to its message. Everybody sees it, also if it is ephemeral, unless
    /// [`ClientBuilder::private_answers`](crate::client::ClientBuilder::private_answers) says otherwise.
    pub async fn reply(&self, message: impl Into<CreateMessage>) -> Result<Reply> {
        let message = message.into();
        let http = self.http().clone();
        let interaction = match &self.0.origin {
            Origin::Interaction(interaction) => interaction,
            Origin::Message { message: command, .. } => return self.answer_message(command, message).await,
        };
        if self.is_autocomplete() {
            return Err(ResponseError::Autocomplete.into());
        }
        let (application, token) = (interaction.application_id, &interaction.token);
        let original = Reply { http: http.clone(), place: Place::Original(application, token.clone()) };
        let unanswered = [Phase::Open, Phase::Thinking, Phase::Waiting, Phase::WaitingAlone];
        match self.0.responder.claim(&unanswered).await {
            Ok(claim) if claim.from == Phase::Open => {
                self.respond(interaction, InteractionResponse::Message(Box::new(message))).await?;
                claim.answered(Phase::Replied);
                Ok(original)
            }
            // Everyone sees "thinking" and what replaces it, so this has to be another message.
            Ok(claim)
                if claim.from == Phase::WaitingAlone
                    || claim.from == Phase::Waiting && message.flags.contains(MessageFlags::EPHEMERAL) =>
            {
                original.delete().await?;
                let sent = token.follow_up(&http, application, message.ephemeral()).await?;
                claim.answered(Phase::Replied);
                Ok(Reply { http, place: Place::FollowUp(application, token.clone(), Box::new(sent)) })
            }
            Ok(claim) => {
                original.edit(message).await?;
                claim.answered(Phase::Replied);
                Ok(original)
            }
            Err(_) => {
                let sent = token.follow_up(&http, application, message).await?;
                Ok(Reply { http, place: Place::FollowUp(application, token.clone(), Box::new(sent)) })
            }
        }
    }

    /// Answers with a text of any length. It is sent as up to five messages, cut by
    /// [`text::split`], or as the file `text.txt` if it is longer than that.
    pub async fn reply_long(&self, text: impl Into<String>) -> Result<Vec<Reply>> {
        let text = text.into();
        let parts = text::split(&text, 2000);
        if parts.len() > 5 {
            return Ok(vec![self.reply(File::new("text.txt", text)).await?]);
        }
        let mut replies = Vec::with_capacity(parts.len());
        for part in parts {
            replies.push(self.reply(part).await?);
        }
        Ok(replies)
    }

    /// Signs a component, so that nobody can change its values. Make the button or menu with the result:
    /// `ctx.sign(CloseTicket { id }).button("Close")`.
    ///
    /// With `owner_only`, only the user of this context can use it. For somebody else, use
    /// [`Client::sign_for`].
    pub fn sign<C: Component>(&self, component: C) -> Signed<C> {
        let owner = (C::SIGN == Sign::Owner).then(|| self.user().id);
        Signed::new(self.client().shared().signer.sign(&component.write_id(), owner))
    }

    /// Signs the custom ID of a form if it wants that.
    fn finish_form(&self, mut form: ModalForm) -> ModalForm {
        if signature::is_marked(&form.custom_id) {
            form.custom_id = self.client().shared().signer.sign(&form.custom_id, Some(self.user().id));
        }
        form
    }

    /// Tells the user why this does not run, and stops. For middleware and [`Run::check`](crate::handler::Run::check).
    ///
    /// The reason can be a text of your own. What the user sees is up to
    /// [`ClientBuilder::on_denied`](crate::client::ClientBuilder::on_denied).
    pub async fn deny<T>(&self, reason: impl Into<Denied>) -> Result<Flow<T>> {
        self.tell(reason.into()).await?;
        Ok(Flow::Stop)
    }

    /// Like [`deny`](Self::deny), without an answer for a middleware. Not reaching the user is no error.
    pub(crate) async fn tell(&self, denied: Denied) -> Result {
        if let Some(trial) = self.trials().last_mut() {
            trial.get_or_insert(denied);
            return Ok(());
        }
        // Before the answer, because the user may try again at once.
        cooldown::settle(self).await;
        if self.is_autocomplete() {
            return Ok(());
        }
        if let Err(error) = self.client().explain(self.clone(), denied).await {
            tracing::warn!(handler = self.name(), %error, "could not tell the user why this did not run");
        }
        Ok(())
    }

    fn trials(&self) -> MutexGuard<'_, Vec<Option<Denied>>> {
        self.0.trials.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// From here on, refusals are kept instead of told. Every call needs its [`end_trial`](Self::end_trial).
    pub(crate) fn begin_trial(&self) {
        self.trials().push(None);
    }

    /// The first refusal since the trial began.
    pub(crate) fn end_trial(&self) -> Option<Denied> {
        self.trials().pop().flatten()
    }

    /// Goes on only if both the user and the bot stand above somebody, and tells the user otherwise. This is
    /// for [`Run::check`](crate::handler::Run::check) of commands such as `ban`.
    pub async fn require_above(&self, target: UserId) -> Result<Flow> {
        if !self.can_moderate(target).await? {
            return self.deny(Denied::TargetAboveUser).await;
        }
        if !self.bot_can_moderate(target).await? {
            return self.deny(Denied::TargetAboveBot).await;
        }
        Ok(Flow::Continue(()))
    }

    pub(crate) fn keep_output<H: 'static>(&self, output: Box<dyn Any + Send>) {
        let mut outputs = self.0.outputs.lock().unwrap_or_else(PoisonError::into_inner);
        outputs.push((TypeId::of::<H>(), output));
    }

    pub(crate) fn take_output<H: 'static, T: 'static>(&self) -> Option<T> {
        let mut outputs = self.0.outputs.lock().unwrap_or_else(PoisonError::into_inner);
        let index = outputs.iter().position(|(handler, _)| *handler == TypeId::of::<H>())?;
        let (_, output) = outputs.swap_remove(index);
        output.downcast().ok().map(|output| *output)
    }

    pub(crate) fn keep_use(&self, taken: Taken) {
        self.0.uses.lock().unwrap_or_else(PoisonError::into_inner).push(taken);
    }

    /// Takes out the uses that fit.
    pub(crate) fn take_uses(&self, fits: impl Fn(&Taken) -> bool) -> Vec<Taken> {
        let mut uses = self.0.uses.lock().unwrap_or_else(PoisonError::into_inner);
        uses.extract_if(.., |taken| fits(taken)).collect()
    }

    /// Shows "thinking" until [`reply`](Self::reply) is called, which may then take up to 15 minutes.
    ///
    /// Does nothing if something was already answered. A prefix command shows "typing" instead.
    pub async fn defer(&self) -> Result {
        self.defer_as(InteractionResponse::DeferMessage { ephemeral: false }, Phase::Thinking).await
    }

    /// Like [`defer`](Self::defer), but only the user sees it and the answer.
    pub async fn defer_ephemeral(&self) -> Result {
        self.defer_as(InteractionResponse::DeferMessage { ephemeral: true }, Phase::Thinking).await
    }

    pub(crate) async fn defer_as(&self, response: InteractionResponse, phase: Phase) -> Result {
        let alone = matches!(response, InteractionResponse::DeferMessage { ephemeral: true });
        let Some(interaction) = self.interaction() else {
            self.0.alone.fetch_or(alone, Ordering::Relaxed);
            self.0.typing.store(true, Ordering::Relaxed);
            return Ok(self.http().trigger_typing_indicator(self.channel_id()).await?);
        };
        match self.0.responder.claim(&[Phase::Open]).await {
            Ok(claim) => {
                self.respond(interaction, response).await?;
                claim.answered(phase);
            }
            Err(Phase::Waiting) if alone => {
                if let Ok(claim) = self.0.responder.claim(&[Phase::Waiting]).await {
                    claim.answered(Phase::WaitingAlone);
                }
            }
            Err(_) => {}
        }
        Ok(())
    }

    /// Discord shows "typing" for 10 seconds. This keeps it there until something is answered.
    pub(crate) async fn keep_typing(&self) -> Infallible {
        loop {
            sleep(Duration::from_secs(8)).await;
            if self.0.typing.load(Ordering::Relaxed)
                && let Err(error) = self.http().trigger_typing_indicator(self.channel_id()).await
            {
                tracing::debug!(%error, "could not show that a command is still running");
            }
        }
    }

    /// Acknowledges the interaction for a handler that is slow. Does nothing if something was answered.
    pub(crate) async fn defer_late(&self) {
        if self.0.never_defer.load(Ordering::Relaxed) || self.0.responder.phase() != Phase::Open {
            return;
        }
        let Some(interaction) = self.interaction() else { return };
        let (response, phase) = match interaction.data {
            InteractionData::Command(_) => (InteractionResponse::DeferMessage { ephemeral: false }, Phase::Waiting),
            InteractionData::Component(_) | InteractionData::Modal(_) => {
                (InteractionResponse::DeferUpdate, Phase::Updated)
            }
            _ => return,
        };
        if let Err(error) = self.defer_as(response, phase).await {
            tracing::warn!(handler = self.name(), %error, "could not tell Discord that the handler is still running");
        }
    }

    /// Whether the user waits for an answer that no longer comes.
    pub(crate) fn is_left_open(&self) -> bool {
        let waits = [Phase::Open, Phase::Thinking, Phase::Waiting, Phase::WaitingAlone];
        // Somebody who still has the context may answer later.
        self.interaction().is_some() && Arc::strong_count(&self.0) == 1 && waits.contains(&self.0.responder.phase())
    }

    async fn respond(&self, interaction: &Interaction, response: InteractionResponse) -> Result {
        Ok(self.http().create_interaction_response(interaction.id, &interaction.token, response).await?)
    }

    /// Sends a response that is only possible as the first one.
    async fn respond_first(&self, response: InteractionResponse, name: &'static str) -> Result {
        let interaction = self.interaction().ok_or(ResponseError::Prefix(name))?;
        let claim = self.0.responder.claim(&[Phase::Open]).await.map_err(|_| ResponseError::Late(name))?;
        self.respond(interaction, response).await?;
        claim.answered(Phase::Replied);
        Ok(())
    }

    pub(crate) async fn open_form(&self, form: ModalForm) -> Result {
        self.respond_first(InteractionResponse::Modal(self.finish_form(form)), "a form").await
    }

    /// Opens a form that [`try_again`](Context::try_again) has kept.
    pub(crate) async fn open_kept(&self, key: &str) -> Result {
        let Ok(key) = key.parse::<Stashed<Kept>>() else { return self.tell(Denied::Expired).await };
        match key.load(self.client()).await? {
            Some(kept) if kept.user == self.user().id => self.open_form(kept.form).await,
            Some(_) => self.tell(Denied::NotYours).await,
            None => self.tell(Denied::Expired).await,
        }
    }

    async fn launch(&self) -> Result<LaunchedActivity> {
        let interaction = self.interaction().ok_or(ResponseError::Prefix("an Activity"))?;
        let claim = self.0.responder.claim(&[Phase::Open]).await.map_err(|_| ResponseError::Late("an Activity"))?;
        let launch = InteractionResponse::LaunchActivity;
        let request = self.http().create_interaction_response_with_result(interaction.id, &interaction.token, launch);
        let answer = request.await?;
        claim.answered(Phase::Replied);
        Ok(answer.resource.and_then(|resource| resource.activity_instance).unwrap_or_default())
    }

    /// Changes the message a component or modal belongs to.
    pub(crate) async fn update_message(&self, message: EditMessage) -> Result {
        let interaction = self.interaction().ok_or(ResponseError::Prefix("an update"))?;
        match self.0.responder.claim(&[Phase::Open]).await {
            Ok(claim) => {
                self.respond(interaction, InteractionResponse::Update(Box::new(message))).await?;
                claim.answered(Phase::Updated);
            }
            Err(Phase::Updated) => {
                let webhook = interaction.token.webhook(interaction.application_id);
                self.http().update_original_webhook_message(webhook, interaction.token.expose(), message).await?;
            }
            Err(_) => {
                let target = interaction.message.as_ref().ok_or(ResponseError::NoMessage)?;
                self.http().update_message(target.channel_id, target.id, message).await?;
            }
        }
        Ok(())
    }

    /// The options of a command as the user filled them in. Commands get them as their fields. This is for
    /// [`on_other_command`](crate::client::ClientBuilder::on_other_command) and for middleware.
    ///
    /// For a prefix command, they are only there once its checks are over.
    pub fn options(&self) -> Result<Options<'_>> {
        if let Some(filled) = self.0.filled.get() {
            return Ok(Options::new(filled));
        }
        match &self.0.origin {
            Origin::Interaction(interaction) => match &interaction.data {
                InteractionData::Command(data) | InteractionData::Autocomplete(data) => Ok(Options::new(data)),
                _ => Err(ResponseError::NoCommand.into()),
            },
            Origin::Message { chosen, .. } => Ok(Options::new(chosen)),
        }
    }
}

/// Why a response is not possible here.
#[derive(Debug, thiserror::Error)]
pub(crate) enum ResponseError {
    #[error("{0} is not possible for a prefix command")]
    Prefix(&'static str),
    #[error("{0} has to be the first response, but something was already answered")]
    Late(&'static str),
    #[error("the interaction has no message to update")]
    NoMessage,
    #[error("the user does not accept direct messages")]
    NoDirectMessages,
    #[error("the interaction is not a command")]
    NoCommand,
    #[error("the interaction is not a form")]
    NoForm,
    #[error("a message is not possible while the user types an option")]
    Autocomplete,
}

impl<S, M: Middleware<S>> Context<S, M, kind::Command> {
    /// Opens a form. It has to be the first response.
    pub async fn open(&self, form: ModalForm) -> Result {
        self.open_form(form).await
    }

    /// Launches the app's Activity. It has to be the first response.
    ///
    /// The returned ID is the one for [`Http::get_activity_instance`], which tells who takes part.
    pub async fn launch_activity(&self) -> Result<LaunchedActivity> {
        self.launch().await
    }
}

impl<S, M: Middleware<S>> Context<S, M, kind::Component> {
    /// Opens a form. It has to be the first response.
    pub async fn open(&self, form: ModalForm) -> Result {
        self.open_form(form).await
    }

    /// Launches the app's Activity. It has to be the first response.
    ///
    /// The returned ID is the one for [`Http::get_activity_instance`], which tells who takes part.
    pub async fn launch_activity(&self) -> Result<LaunchedActivity> {
        self.launch().await
    }

    /// Changes the message the component sits on.
    pub async fn update(&self, message: impl Into<EditMessage>) -> Result {
        self.update_message(message.into()).await
    }

    /// Acknowledges the click without showing anything. [`update`](Self::update) may follow later.
    pub async fn defer_update(&self) -> Result {
        self.defer_as(InteractionResponse::DeferUpdate, Phase::Updated).await
    }

    /// The message the component sits on.
    pub fn message(&self) -> Option<&Message> {
        self.interaction()?.message.as_deref()
    }

    /// What the user picked in a select menu. Values that do not fit the type are left out.
    pub fn values<T: SelectValue>(&self) -> Vec<T> {
        match self.interaction().map(|interaction| &interaction.data) {
            Some(InteractionData::Component(data)) => {
                data.values.iter().filter_map(|value| T::read(value, &data.resolved)).collect()
            }
            _ => Vec::new(),
        }
    }
}

/// The start of the custom ID of buttons that open a form again.
pub(crate) const AGAIN: &str = "kido.again.";

/// A form that somebody has to correct.
#[derive(Serialize, Deserialize)]
struct Kept {
    user: UserId,
    form: ModalForm,
}

impl<S, M: Middleware<S>> Context<S, M, kind::Modal> {
    /// Says what is wrong with the form, with a button that opens it again. Everything the user has entered is still
    /// there, except files.
    ///
    /// `form` is the same form as the first time, mostly from the function `form` of the struct. Only the user sees
    /// the message. The button has the title of the form, and works for an hour.
    pub async fn try_again(&self, form: ModalForm, problem: impl Into<CreateMessage>) -> Result {
        let Some(InteractionData::Modal(entered)) = self.interaction().map(|all| &all.data) else {
            return Err(ResponseError::NoForm.into());
        };
        let label = form.title.clone();
        let kept = Kept { user: self.user().id, form: form.fill(entered) };
        let key = self.client().stash(&kept, Duration::from_secs(60 * 60)).await?;
        let button = ActionRow::new([Button::primary(format!("{AGAIN}{key}"), label)]);
        let message = problem.into().ephemeral().component(button);
        if self.is_again() {
            self.update(EditMessage::from(message).keep_attachments([])).await
        } else {
            self.reply(message).await.map(drop)
        }
    }

    /// Whether the form came from the message of an earlier [`try_again`](Self::try_again).
    fn is_again(&self) -> bool {
        let message = self.interaction().and_then(|all| all.message.as_ref());
        let Some(AnyComponent::ActionRow(row)) = message.and_then(|message| message.components.last()) else {
            return false;
        };
        matches!(row.components.as_slice(), [AnyComponent::Button(button)]
            if button.custom_id.as_ref().is_some_and(|id| id.starts_with(AGAIN)))
    }

    /// Launches the app's Activity. It has to be the first response.
    ///
    /// The returned ID is the one for [`Http::get_activity_instance`], which tells who takes part.
    pub async fn launch_activity(&self) -> Result<LaunchedActivity> {
        self.launch().await
    }

    /// Changes the message with the component that opened the form. Fails if a command opened it.
    pub async fn update(&self, message: impl Into<EditMessage>) -> Result {
        self.update_message(message.into()).await
    }

    /// Acknowledges the form without showing anything.
    pub async fn defer_update(&self) -> Result {
        self.defer_as(InteractionResponse::DeferUpdate, Phase::Updated).await
    }
}

/// The context for suggesting option values.
pub struct AutocompleteContext<S> {
    base: BaseContext<S>,
    /// How many subcommand names to step over.
    depth: usize,
}

impl<S> fmt::Debug for AutocompleteContext<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AutocompleteContext").field("base", &self.base).finish_non_exhaustive()
    }
}

impl<S> Deref for AutocompleteContext<S> {
    type Target = BaseContext<S>;

    fn deref(&self) -> &BaseContext<S> {
        &self.base
    }
}

impl<S: State> AutocompleteContext<S> {
    pub(crate) fn new(base: BaseContext<S>) -> Self {
        Self { base, depth: 0 }
    }

    /// The options filled in so far. Discord does not check them yet, so they may not fit their type.
    pub fn filled_in(&self) -> Result<Options<'_>> {
        let mut options = self.base.options()?;
        for _ in 0..self.depth {
            (_, options) = options.subcommand().ok_or(crate::command::OptionError::SUBCOMMAND)?;
        }
        Ok(options)
    }

    /// Used by derives to go into the chosen subcommand.
    #[doc(hidden)]
    pub fn into_subcommand(mut self) -> Result<(String, Self)> {
        let (name, _) = self.filled_in()?.subcommand().ok_or(crate::command::OptionError::SUBCOMMAND)?;
        let name = name.to_owned();
        self.depth += 1;
        Ok((name, self))
    }

    /// Used by derives to find the option being typed.
    #[doc(hidden)]
    pub fn focused(&self) -> Option<(&str, String)> {
        let option = self.filled_in().ok()?.focused()?;
        let text = option.value.as_ref().map(|value| value.as_str().map_or_else(|| value.to_string(), str::to_owned));
        Some((&option.name, text.unwrap_or_default()))
    }

    /// Used by derives to ask one source of suggestions.
    #[doc(hidden)]
    pub async fn suggest<A: Autocomplete<S>>(&self, input: &str) -> Result<Vec<CommandChoice>, Error> {
        A::suggest(self, input).await
    }
}
