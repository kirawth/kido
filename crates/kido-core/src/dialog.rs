//! Ready-made questions, pages and forms with several steps.
//!
//! They wait inside the handler until the user is done, and then switch their buttons off. They end when the
//! bot stops. For buttons that should outlive that, write a [`Component`](crate::component::Component).

mod steps;

use std::collections::HashMap;
use std::fmt;
use std::pin::pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use tokio::time::timeout;

use crate::collector::Collector;
use crate::context::{BaseContext, ComponentContext, Context};
use crate::denied::Denied;
use crate::handler::State;
use crate::model::component::*;
use crate::model::*;
use crate::{BoxFuture, Result};
pub use steps::Steps;

/// How long to build a page before Discord hears that it takes a while. It waits 3 seconds.
const SLOW: Duration = Duration::from_secs(2);
/// Messages to an interaction can be changed for 15 minutes.
const LONGEST: Duration = Duration::from_secs(14 * 60);

/// Custom IDs that only one dialog has.
struct Ids(String);

impl Ids {
    fn new<S: State>(ctx: &BaseContext<S>) -> Self {
        // One handler can ask several times.
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let occasion = match ctx.interaction() {
            Some(interaction) => interaction.id.get(),
            None => ctx.command_message().map_or(0, |message| message.id.get()),
        };
        Self(format!("kido.dialog.{occasion}.{}.", NEXT.fetch_add(1, Ordering::Relaxed)))
    }

    fn of(&self, action: &str) -> String {
        format!("{}{action}", self.0)
    }

    /// Everything that somebody does with this dialog.
    fn collect<S: State>(&self, ctx: &BaseContext<S>, time: Duration) -> Collector<S, BaseContext<S>> {
        let start = self.0.clone();
        let accept = move |ctx: &BaseContext<S>| custom_id(ctx).is_some_and(|id| id.starts_with(&start));
        ctx.client().collect_interactions(time, accept)
    }
}

fn custom_id<S>(ctx: &BaseContext<S>) -> Option<&str> {
    match &ctx.interaction()?.data {
        InteractionData::Component(data) => Some(&data.custom_id),
        InteractionData::Modal(data) => Some(&data.custom_id),
        _ => None,
    }
}

/// The next thing that this user does. Everybody else hears that it is not for them.
async fn next_of<S: State>(
    user: Option<UserId>,
    collector: &mut Collector<S, BaseContext<S>>,
) -> Result<Option<BaseContext<S>>> {
    while let Some(ctx) = collector.next().await {
        if user.is_none_or(|user| ctx.user().id == user) {
            return Ok(Some(ctx));
        }
        ctx.deny::<()>(Denied::NotYours).await?;
    }
    Ok(None)
}

/// Only changes the components.
fn disabled(message: &CreateMessage) -> EditMessage {
    message.clone().disabled().components.into_iter().fold(EditMessage::new(), EditMessage::component)
}

/// Switches buttons off once nobody waits for them. The message may be gone by then.
fn log_failure<T>(result: Result<T>) {
    if let Err(error) = result {
        tracing::debug!(%error, "could not switch off the buttons of a message");
    }
}

/// Asks the user yes or no.
///
/// ```no_run
/// # use std::time::Duration;
/// # use kido_core::{Result, context::BaseContext, dialog::Confirm, handler::State};
/// # async fn example<S: State>(ctx: BaseContext<S>) -> Result {
/// if Confirm::new("Delete all 30 warnings?").yes("Delete").danger().ask(&ctx).await? {
///     // ...
/// }
/// # Ok(())
/// # }
/// ```
#[derive(Clone, Debug)]
#[must_use = "nothing is asked before `ask`"]
pub struct Confirm {
    message: CreateMessage,
    yes: String,
    no: String,
    style: ButtonStyle,
    time: Duration,
    user: Option<UserId>,
}

/// What [`Confirm::wait`] got.
#[derive(Debug)]
pub enum Answer<S: State> {
    /// The user agreed. Answer the click, such as with [`update`](Context::update). With a new
    /// [`CreateMessage`], that replaces the question and its buttons.
    Yes(ComponentContext<S>),
    /// The user did not agree. The click wants an answer as well.
    No(ComponentContext<S>),
    /// The time was over. The buttons are switched off.
    Nothing,
}

impl Confirm {
    /// A question with the buttons "Yes" and "No", for one minute.
    pub fn new(question: impl Into<CreateMessage>) -> Self {
        Self {
            message: question.into(),
            yes: "Yes".into(),
            no: "No".into(),
            style: ButtonStyle::Success,
            time: Duration::from_secs(60),
            user: None,
        }
    }

    /// The label of the button that agrees.
    pub fn yes(mut self, label: impl Into<String>) -> Self {
        self.yes = label.into();
        self
    }

    /// The label of the other button.
    pub fn no(mut self, label: impl Into<String>) -> Self {
        self.no = label.into();
        self
    }

    /// Makes the button that agrees red, for what cannot be undone.
    pub fn danger(mut self) -> Self {
        self.style = ButtonStyle::Danger;
        self
    }

    /// How long to wait, up to 14 minutes.
    pub fn time(mut self, time: Duration) -> Self {
        self.time = time.min(LONGEST);
        self
    }

    /// Asks somebody else than the user of the command, such as the other side of a trade.
    pub fn user(mut self, user: UserId) -> Self {
        self.user = Some(user);
        self
    }

    /// Asks, and waits for the answer. No answer counts as no. The question stays, with its buttons off.
    pub async fn ask<S: State>(self, ctx: &BaseContext<S>) -> Result<bool> {
        let (click, yes, message) = match self.run(ctx).await? {
            (Answer::Yes(click), message) => (click, true, message),
            (Answer::No(click), message) => (click, false, message),
            (Answer::Nothing, _) => return Ok(false),
        };
        click.update(disabled(&message)).await?;
        Ok(yes)
    }

    /// Like [`ask`](Self::ask), but leaves it to you to answer the click, and tells "no" and no answer apart.
    pub async fn wait<S: State>(self, ctx: &BaseContext<S>) -> Result<Answer<S>> {
        Ok(self.run(ctx).await?.0)
    }

    async fn run<S: State>(self, ctx: &BaseContext<S>) -> Result<(Answer<S>, CreateMessage)> {
        let ids = Ids::new(ctx);
        let yes = ids.of("yes");
        let buttons = [
            Button::primary(yes.clone(), self.yes).style(self.style),
            Button::primary(ids.of("no"), self.no).style(ButtonStyle::Secondary),
        ];
        let message = self.message.component(ActionRow::new(buttons));
        let mut clicks = ids.collect(ctx, self.time);
        let reply = ctx.reply(message.clone()).await?;
        let user = self.user.unwrap_or(ctx.user().id);
        let answer = match next_of(Some(user), &mut clicks).await? {
            Some(click) if custom_id(&click) == Some(&yes) => Answer::Yes(Context::new(click, ())),
            Some(click) => Answer::No(Context::new(click, ())),
            None => {
                log_failure(reply.edit(disabled(&message)).await.map_err(Into::into));
                Answer::Nothing
            }
        };
        Ok((answer, message))
    }
}

/// How to ask for one thing.
pub(crate) enum Ask {
    Menu(Vec<SelectOption>),
    User,
    Role,
    Mentionable,
    Channel(Vec<ChannelType>),
    YesOrNo,
    /// The name of the input.
    Text(String),
}

/// Asks the user for a value and returns it as they would have typed it. `None` if they do not answer within a
/// minute. The question is deleted again.
pub(crate) async fn ask<S: State>(ctx: &BaseContext<S>, question: String, ask: Ask) -> Result<Option<String>> {
    let ids = Ids::new(ctx);
    let id = ids.of("pick");
    let yes = ids.of("yes");
    let row = match &ask {
        Ask::Menu(options) => {
            ActionRow::new([StringSelect::new(id, options.iter().take(25).cloned().collect::<Vec<_>>())])
        }
        Ask::User => ActionRow::new([UserSelect::new(id)]),
        Ask::Role => ActionRow::new([RoleSelect::new(id)]),
        Ask::Mentionable => ActionRow::new([MentionableSelect::new(id)]),
        Ask::Channel(kinds) if kinds.is_empty() => ActionRow::new([ChannelSelect::new(id)]),
        Ask::Channel(kinds) => ActionRow::new([ChannelSelect::new(id).channel_types(kinds.clone())]),
        Ask::YesOrNo => ActionRow::new([Button::primary(yes.clone(), "Yes"), Button::primary(ids.of("no"), "No")]),
        Ask::Text(name) => ActionRow::new([Button::primary(ids.of("open"), name)]),
    };
    let mut actions = ids.collect(ctx, Duration::from_secs(60));
    let reply = ctx.reply(CreateMessage::new().content(question).component(row)).await?;
    let mut answer = None;
    while let Some(action) = next_of(Some(ctx.user().id), &mut actions).await? {
        answer = match action.interaction().map(|interaction| &interaction.data) {
            Some(InteractionData::Component(data)) => match &ask {
                Ask::Text(name) => {
                    let input = TextInput::new("value", TextInputStyle::Short);
                    let form = ModalForm::new(ids.of("form"), name).child(Label::around(name, input));
                    ComponentContext::<S>::new(action, ()).open(form).await?;
                    continue;
                }
                Ask::YesOrNo => Some(if data.custom_id == yes { "yes" } else { "no" }.to_owned()),
                _ => data.values.first().cloned(),
            },
            Some(InteractionData::Modal(data)) => match data.get("value") {
                Some(ModalValue::Text(text)) => Some(text.clone()),
                _ => None,
            },
            _ => None,
        };
        action.defer_late().await;
        break;
    }
    log_failure(reply.delete().await.map_err(Into::into));
    Ok(answer)
}

type Build<'a> = Box<dyn Fn(usize) -> BoxFuture<'a, Result<CreateMessage>> + Send + Sync + 'a>;
type Search<'a> = Box<dyn Fn(String) -> BoxFuture<'a, Result<Option<usize>>> + Send + Sync + 'a>;

/// A message with pages to turn.
///
/// ```no_run
/// # use kido_core::{Result, context::BaseContext, dialog::Pages, handler::State, model::CreateMessage};
/// # async fn example<S: State>(ctx: BaseContext<S>, names: Vec<String>) -> Result {
/// let pages: Vec<_> = names.chunks(10).map(|names| names.join("\n")).collect();
/// Pages::of(pages).show(&ctx).await?;
/// # Ok(())
/// # }
/// ```
#[must_use = "nothing is shown before `show`"]
pub struct Pages<'a> {
    count: usize,
    first: usize,
    build: Build<'a>,
    search: Option<Search<'a>>,
    cache: bool,
    public: bool,
    idle: Duration,
    texts: PageTexts,
}

impl fmt::Debug for Pages<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Pages").field("count", &self.count).finish_non_exhaustive()
    }
}

/// The words of [`Pages`].
#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(clippy::exhaustive_structs, reason = "made with `..Default::default()`")]
pub struct PageTexts {
    /// On the button to the first page.
    pub first: String,
    /// On the button to the page before.
    pub back: String,
    /// On the button to the next page.
    pub next: String,
    /// On the button to the last page.
    pub last: String,
    /// Title of the form to go to a page, and the label of its input.
    pub jump: String,
    /// The same if the pages can be searched.
    pub search: String,
    /// If there is no such page.
    pub not_found: String,
}

impl Default for PageTexts {
    fn default() -> Self {
        Self {
            first: "«".into(),
            back: "‹".into(),
            next: "›".into(),
            last: "»".into(),
            jump: "Go to page".into(),
            search: "Page or search".into(),
            not_found: "There is no such page.".into(),
        }
    }
}

impl<'a> Pages<'a> {
    /// Pages that are built when somebody opens them. The first one is 0. Each is only built once, unless
    /// [`fresh`](Self::fresh) is set.
    ///
    /// Without any page, the function still gets 0, so that it can say that there is nothing.
    pub fn new<F>(count: usize, build: impl Fn(usize) -> F + Send + Sync + 'a) -> Self
    where
        F: Future<Output = Result<CreateMessage>> + Send + 'a,
    {
        Self {
            count: count.max(1),
            first: 0,
            build: Box::new(move |page| Box::pin(build(page))),
            search: None,
            cache: true,
            public: false,
            idle: Duration::from_secs(5 * 60),
            texts: PageTexts::default(),
        }
    }

    /// Pages that are there already.
    pub fn of<M: Into<CreateMessage>>(pages: impl IntoIterator<Item = M>) -> Self {
        let pages: Arc<[CreateMessage]> = pages.into_iter().map(Into::into).collect();
        let build = {
            let pages = pages.clone();
            move |page: usize| std::future::ready(Ok(pages.get(page).cloned().unwrap_or_default()))
        };
        Self::new(pages.len(), build).fresh()
    }

    /// Opens at this page instead of the first one, which is 0.
    pub fn start(mut self, page: usize) -> Self {
        self.first = page;
        self
    }

    /// Lets users search. The function gets what they typed and returns the page.
    pub fn search<F>(mut self, search: impl Fn(String) -> F + Send + Sync + 'a) -> Self
    where
        F: Future<Output = Result<Option<usize>>> + Send + 'a,
    {
        self.search = Some(Box::new(move |text| Box::pin(search(text))));
        self
    }

    /// Builds a page again each time it is opened.
    pub fn fresh(mut self) -> Self {
        self.cache = false;
        self
    }

    /// Everybody may turn the pages, not only the user of the command.
    pub fn public(mut self) -> Self {
        self.public = true;
        self
    }

    /// Ends when nobody turned a page for this long, 5 minutes by default and up to 14.
    pub fn idle(mut self, time: Duration) -> Self {
        self.idle = time.min(LONGEST);
        self
    }

    /// Changes the words, for example to the language of the user.
    pub fn texts(mut self, texts: PageTexts) -> Self {
        self.texts = texts;
        self
    }
}

impl Pages<'_> {
    /// Shows the pages, and waits until they end.
    ///
    /// Everybody may see them. For the user alone, call [`defer_ephemeral`](BaseContext::defer_ephemeral) before.
    pub async fn show<S: State>(self, ctx: &BaseContext<S>) -> Result {
        let ids = Ids::new(ctx);
        let mut opened = HashMap::new();
        let mut current = self.first.min(self.count - 1);
        let mut shown = self.page(current, &ids, &mut opened).await?;
        if self.count == 1 {
            ctx.reply(shown).await?;
            return Ok(());
        }
        let mut actions = ids.collect(ctx, self.idle);
        let reply = ctx.reply(shown.clone()).await?;
        let mut latest = None;
        let user = (!self.public).then(|| ctx.user().id);
        while let Some(action) = next_of(user, &mut actions).await? {
            actions.restart(self.idle);
            let wanted = custom_id(&action).and_then(|id| id.strip_prefix(&ids.0)).unwrap_or_default();
            let target = match wanted {
                "first" => 0,
                "back" => current.saturating_sub(1),
                "next" => current + 1,
                "last" => self.count - 1,
                "jump" => {
                    ComponentContext::<S>::new(action, ()).open(self.form(&ids)).await?;
                    continue;
                }
                _ => match self.find(&action).await? {
                    Some(page) => page,
                    None => {
                        action.reply(CreateMessage::new().content(self.texts.not_found.clone()).ephemeral()).await?;
                        continue;
                    }
                },
            };
            current = target.min(self.count - 1);
            shown = {
                let mut page = pin!(self.page(current, &ids, &mut opened));
                match timeout(SLOW, &mut page).await {
                    Ok(page) => page?,
                    Err(_) => {
                        action.defer_late().await;
                        page.await?
                    }
                }
            };
            action.update_message(EditMessage::from(shown.clone()).keep_attachments([])).await?;
            latest = Some(action);
        }
        // Each click lets the message be changed for another 15 minutes.
        log_failure(match latest {
            Some(action) => action.update_message(disabled(&shown)).await,
            None => reply.edit(disabled(&shown)).await.map(drop).map_err(Into::into),
        });
        Ok(())
    }

    /// A page with its buttons.
    async fn page(&self, page: usize, ids: &Ids, opened: &mut HashMap<usize, CreateMessage>) -> Result<CreateMessage> {
        let message = match opened.get(&page) {
            Some(message) => message.clone(),
            None => {
                let message = (self.build)(page).await?;
                if self.cache {
                    opened.insert(page, message.clone());
                }
                message
            }
        };
        if self.count == 1 {
            return Ok(message);
        }
        let button = |action, label: &str, off| {
            Button::primary(ids.of(action), label).style(ButtonStyle::Secondary).disabled(off)
        };
        let (start, end) = (page == 0, page + 1 == self.count);
        Ok(message.component(ActionRow::new([
            button("first", &self.texts.first, start),
            button("back", &self.texts.back, start),
            button("jump", &format!("{}/{}", page + 1, self.count), false),
            button("next", &self.texts.next, end),
            button("last", &self.texts.last, end),
        ])))
    }

    /// Asks for a page.
    fn form(&self, ids: &Ids) -> ModalForm {
        let words = if self.search.is_some() { &self.texts.search } else { &self.texts.jump };
        let input = TextInput::new("page", TextInputStyle::Short).max_length(100_u32);
        ModalForm::new(ids.of("go"), words).child(Label::around(words, input))
    }

    /// The page that the user typed or searched for.
    async fn find<S>(&self, form: &BaseContext<S>) -> Result<Option<usize>> {
        let typed = match form.interaction().map(|interaction| &interaction.data) {
            Some(InteractionData::Modal(data)) => match data.get("page") {
                Some(ModalValue::Text(text)) => text.trim(),
                _ => return Ok(None),
            },
            _ => return Ok(None),
        };
        let number = typed.parse().ok().and_then(|number: usize| number.checked_sub(1));
        match (number.filter(|page| *page < self.count), &self.search) {
            (None, Some(search)) => Ok(search(typed.to_owned()).await?.filter(|page| *page < self.count)),
            (page, _) => Ok(page),
        }
    }
}
