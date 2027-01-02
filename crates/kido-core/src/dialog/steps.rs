//! Several forms, one after the other.

use std::collections::HashMap;
use std::fmt;
use std::time::Duration;

use super::{Ids, LONGEST, custom_id, disabled, log_failure, next_of};
use crate::Result;
use crate::context::BaseContext;
use crate::custom_id::Captures;
use crate::handler::State;
use crate::modal::{Inputs, Modal};
use crate::model::component::{ActionRow, Button};
use crate::model::*;
use crate::reply::{Phase, Reply};

/// Asks with several forms, one after the other.
///
/// Discord opens no form in answer to another one. So between two forms, the user sees a message with a button that
/// opens the next. They can also press it again after closing a form by mistake, and find what they have sent before.
///
/// ```no_run
/// use kido_core::Result;
/// use kido_core::context::BaseContext;
/// use kido_core::dialog::Steps;
/// use kido_core::handler::State;
/// use kido_core::modal::Modal;
/// use kido_core::model::ModalForm;
///
/// // `Person` and `Address` have `#[derive(Modal)]`, which also writes their `form` functions.
/// async fn order<S: State, Person: Modal, Address: Modal>(
///     ctx: &BaseContext<S>,
///     person: ModalForm,
///     address: ModalForm,
/// ) -> Result {
///     let mut steps = Steps::new(ctx);
///     let Some(person) = steps.ask::<Person>(person).await? else { return Ok(()) };
///     steps.say("Thank you. Where do you live?");
///     let Some(address) = steps.ask::<Address>(address).await? else { return Ok(()) };
///     // ...
///     steps.finish("We are on our way.").await
/// }
/// ```
#[must_use = "nothing is asked before `ask`"]
pub struct Steps<S: State> {
    ids: Ids,
    /// What the user did last. The next answer belongs to it.
    ctx: BaseContext<S>,
    user: UserId,
    /// The message with the button, once there is one, and whether the last form came from it.
    message: Option<Reply>,
    from_message: bool,
    /// What was sent, by the pattern of the form.
    sent: HashMap<&'static str, ModalData>,
    asked: usize,
    text: CreateMessage,
    button: String,
    time: Duration,
}

impl<S: State> fmt::Debug for Steps<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Steps").field("asked", &self.asked).finish_non_exhaustive()
    }
}

impl<S: State> Steps<S> {
    /// Starts with a command, a click or a submitted form. Nothing may have answered it yet.
    pub fn new(ctx: &BaseContext<S>) -> Self {
        Self {
            ids: Ids::new(ctx),
            ctx: ctx.clone(),
            user: ctx.user().id,
            message: None,
            from_message: false,
            sent: HashMap::new(),
            asked: 0,
            text: "There is more to fill in.".into(),
            button: "Continue".into(),
            time: LONGEST,
        }
    }

    /// The label of the button that opens the next form. "Continue" by default.
    pub fn button(mut self, label: impl Into<String>) -> Self {
        self.button = label.into();
        self
    }

    /// How long to wait for each form, up to 14 minutes, which is the default.
    pub fn time(mut self, time: Duration) -> Self {
        self.time = time.min(LONGEST);
        self
    }

    /// What the message with the button for the next form says, such as what was wrong with the last one.
    pub fn say(&mut self, message: impl Into<CreateMessage>) {
        self.text = message.into();
    }

    /// The last thing that the user did, to answer it in another way than [`finish`](Self::finish).
    pub fn ctx(&self) -> &BaseContext<S> {
        &self.ctx
    }

    /// Asks with a form. `None` if the user does not send it in time.
    ///
    /// If the same type of form was sent before, it opens with what was in it.
    pub async fn ask<M: Modal>(&mut self, mut form: ModalForm) -> Result<Option<M>> {
        // An ID of its own, so that a form from an earlier try does not end up here.
        let real_id = std::mem::replace(&mut form.custom_id, self.ids.of(&format!("form.{}", self.asked)));
        let open = self.ids.of(&format!("open.{}", self.asked));
        self.asked += 1;
        if let Some(sent) = self.sent.get(M::PATTERN) {
            form = form.fill(sent);
        }
        let mut actions = self.ids.collect(&self.ctx, self.time);
        let is_modal = matches!(self.ctx.interaction().map(|all| &all.data), Some(InteractionData::Modal(_)));
        let can_open = self.ctx.interaction().is_some() && !is_modal && self.ctx.0.responder.phase() == Phase::Open;
        let mut shown = None;
        if can_open {
            self.ctx.open_form(form.clone()).await?;
        } else {
            let button = ActionRow::new([Button::primary(open.clone(), self.button.clone())]);
            let message = self.text.clone().ephemeral().component(button);
            shown = Some(message.clone());
            self.show(message).await?;
        }
        while let Some(action) = next_of(Some(self.user), &mut actions).await? {
            if custom_id(&action) == Some(&open) {
                action.open_form(form.clone()).await?;
                continue;
            }
            let Some(InteractionData::Modal(data)) = action.interaction().map(|all| &all.data) else { continue };
            if data.custom_id != form.custom_id {
                continue;
            }
            let data = data.clone();
            self.ctx = action;
            self.from_message = shown.is_some();
            let id = crate::signature::split(&real_id).0;
            let parsed =
                M::parse(Captures::new(M::PATTERN, id), Inputs(&data)).ok_or("the form has another custom ID")?;
            self.sent.insert(M::PATTERN, *data);
            return Ok(Some(parsed?));
        }
        if let (Some(message), Some(reply)) = (shown, &self.message) {
            log_failure(reply.edit(disabled(&message)).await.map_err(Into::into));
        }
        Ok(None)
    }

    /// Replaces the message with the button, or answers if there was none. Only the user sees it. For something that
    /// everybody should see, use [`ctx`](Self::ctx).
    pub async fn finish(mut self, message: impl Into<CreateMessage>) -> Result {
        self.show(message.into().ephemeral()).await
    }

    async fn show(&mut self, message: CreateMessage) -> Result {
        if self.from_message {
            return self.ctx.update_message(EditMessage::from(message).keep_attachments([])).await;
        }
        self.message = Some(self.ctx.reply(message).await?);
        Ok(())
    }
}
