//! A command that explains the others.
//!
//! ```no_run
//! use kido::help::Help;
//! use kido::prelude::*;
//!
//! # async fn example() -> kido::Result {
//! Client::builder("token").plugin(Help::new()).run().await
//! # }
//! ```
//!
//! It lists the commands by category, searches them, and has a page for each with everything that
//! `#[command(…)]` says about it: `category`, `long_description`, `examples`, `aliases` and so on. It leaves out
//! what is `hidden`, what the user lacks the permissions for, what does not work in this place, and what is
//! switched off with [`Switches`]. [`Help::show_if`] leaves out more.
//!
//! [`Help::texts`] and [`Help::render`] change how it looks.

use std::collections::BTreeSet;
use std::fmt;
use std::str::FromStr;

use crate::Result;
use crate::client::ClientBuilder;
use crate::command::CommandInfo;
use crate::plugin::Plugin;
use crate::prelude::*;
use crate::switches::{Place, Switches};
use crate::text::{code, heading, small};

/// Commands on one page of a list.
const PER_PAGE: usize = 10;
/// Most options in a select menu.
const MENU: usize = 25;
/// Most characters of a page. Discord allows 4000 for the whole message.
const TEXT: usize = 3500;

type Texts = Box<dyn Fn(Option<&Locale>) -> HelpTexts + Send + Sync>;
type Render = Box<dyn Fn(&HelpPage) -> CreateMessage + Send + Sync>;
type Shown = std::pin::Pin<Box<dyn Future<Output = Result<bool>> + Send>>;
type ShowIf<S> = Box<dyn Fn(BaseContext<S>, CommandInfo) -> Shown + Send + Sync>;

/// The plugin with the command `help`. See the [module](self).
#[must_use = "add it with `ClientBuilder::plugin`"]
pub struct Help<S = ()> {
    color: Option<u32>,
    public: bool,
    command: bool,
    texts: Texts,
    render: Render,
    show_if: Option<ShowIf<S>>,
}

impl<S> fmt::Debug for Help<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Help").finish_non_exhaustive()
    }
}

impl<S> Default for Help<S> {
    fn default() -> Self {
        Self {
            color: None,
            public: false,
            command: true,
            texts: Box::new(|_| HelpTexts::default()),
            render: Box::new(HelpPage::message),
            show_if: None,
        }
    }
}

impl<S> Help<S> {
    /// The command in its standard look.
    pub fn new() -> Self {
        Self::default()
    }

    /// The color at the side, as `0xRRGGBB`.
    pub fn color(mut self, color: u32) -> Self {
        self.color = Some(color);
        self
    }

    /// Answers the slash command where everybody sees it. Without this, only the user does.
    pub fn public(mut self) -> Self {
        self.public = true;
        self
    }

    /// Sets the words around the commands, for example in the language of the user. Discord does not tell the
    /// language for prefix commands.
    pub fn texts(mut self, texts: impl Fn(Option<&Locale>) -> HelpTexts + Send + Sync + 'static) -> Self {
        self.texts = Box::new(texts);
        self
    }

    /// Builds the message in your own way. Put [`HelpPage::controls`] into it, or users cannot turn the page.
    pub fn render(mut self, render: impl Fn(&HelpPage) -> CreateMessage + Send + Sync + 'static) -> Self {
        self.render = Box::new(render);
        self
    }

    /// Decides for each command whether a user sees it, for example to leave out what only the owner may use.
    pub fn show_if<F, Fut>(mut self, show: F) -> Self
    where
        F: Fn(BaseContext<S>, CommandInfo) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<bool>> + Send + 'static,
    {
        self.show_if = Some(Box::new(move |ctx, command| Box::pin(show(ctx, command))));
        self
    }

    /// Does not add the command `help`. Write one with another name, and answer it with [`show`].
    pub fn without_command(mut self) -> Self {
        self.command = false;
        self
    }
}

impl<S: State> Plugin<S> for Help<S> {
    fn install(self, bot: ClientBuilder<S>) -> ClientBuilder<S> {
        let bot = if self.command { bot.command::<ShowHelp>() } else { bot };
        bot.component::<Turn>().component::<Pick>().extension(self)
    }
}

/// The words around the commands.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct HelpTexts {
    /// Above the list of all commands.
    pub title: String,
    /// The name of the category for commands without one.
    pub other: String,
    /// Instead of a list, if no command fits the search.
    pub nothing_found: String,
    /// In the menu of categories.
    pub pick_category: String,
    /// In the menu of commands.
    pub pick_command: String,
    /// On the button that leads back to the list.
    pub back: String,
    /// Above how to use a command.
    pub usage: String,
    /// Above its options.
    pub options: String,
    /// Above its examples.
    pub examples: String,
    /// Above its other names.
    pub aliases: String,
    /// Above what is inside of it.
    pub subcommands: String,
    /// Above the permissions that the user needs.
    pub permissions: String,
    /// Above the permissions that the bot needs.
    pub bot_permissions: String,
    /// Below a command for age-restricted channels.
    pub age_restricted: String,
    /// Names permissions.
    pub permission_names: fn(Permissions) -> String,
}

impl Default for HelpTexts {
    fn default() -> Self {
        Self {
            title: "Commands".into(),
            other: "Other".into(),
            nothing_found: "No command fits this.".into(),
            pick_category: "Pick a category".into(),
            pick_command: "Pick a command".into(),
            back: "Back".into(),
            usage: "Usage".into(),
            options: "Options".into(),
            examples: "Examples".into(),
            aliases: "Other names".into(),
            subcommands: "Subcommands".into(),
            permissions: "You need".into(),
            bot_permissions: "The bot needs".into(),
            age_restricted: "Only in age-restricted channels.".into(),
            permission_names: Permissions::names,
        }
    }
}

/// What a page is about.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum HelpContent {
    /// The commands of all categories, sorted by category.
    All(Vec<CommandInfo>),
    /// The commands of a category. `None` for those without one.
    Category(Option<&'static str>, Vec<CommandInfo>),
    /// The commands that fit what the user searched for, the best first.
    Search(String, Vec<CommandInfo>),
    /// A command, and the subcommands that are in it.
    Command(Box<CommandInfo>, Vec<CommandInfo>),
}

/// What the user sees, for [`Help::render`]. Lists only have the commands of this page.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct HelpPage {
    /// What the page is about.
    pub content: HelpContent,
    /// The number of the page, counted from 1.
    pub page: usize,
    /// How many pages the list has.
    pub pages: usize,
    /// What prefix commands start with here. `None` if the bot has no prefix.
    pub prefix: Option<String>,
    /// The words to use.
    pub texts: HelpTexts,
    /// The color from [`Help::color`].
    pub color: Option<u32>,
    /// The menus and buttons that lead to other pages.
    pub controls: Vec<ActionRow>,
}

impl HelpPage {
    /// How to call a command here, such as `/ban` or `!ban`, followed by something else.
    fn call(&self, command: &CommandInfo, text: &str) -> String {
        match &self.prefix {
            Some(prefix) if !command.slash => format!("{prefix}{text}"),
            _ => format!("/{text}"),
        }
    }

    fn category(&self, category: Option<&'static str>) -> String {
        category.map_or_else(|| self.texts.other.clone(), str::to_owned)
    }

    /// The headline.
    pub fn title(&self) -> String {
        match &self.content {
            HelpContent::All(_) => self.texts.title.clone(),
            HelpContent::Category(category, _) => self.category(*category),
            // It is what the user typed.
            HelpContent::Search(text, _) => crate::text::escape(text),
            HelpContent::Command(command, _) => self.call(command, &command.name),
        }
    }

    /// Everything below the headline.
    pub fn text(&self) -> String {
        let text = match &self.content {
            HelpContent::Search(_, commands) | HelpContent::All(commands) if commands.is_empty() => {
                self.texts.nothing_found.clone()
            }
            HelpContent::Category(_, commands) | HelpContent::Search(_, commands) => self.list(commands),
            HelpContent::All(commands) => self.by_category(commands),
            HelpContent::Command(command, inside) => self.about(command, inside),
        };
        clip_lines(text)
    }

    fn list(&self, commands: &[CommandInfo]) -> String {
        let line = |command: &CommandInfo| {
            format!("{} {}", code(self.call(command, &command.name)), command.description).trim_end().to_owned()
        };
        commands.iter().map(line).collect::<Vec<_>>().join("\n")
    }

    fn by_category(&self, commands: &[CommandInfo]) -> String {
        if commands.iter().all(|command| command.category.is_none()) {
            return self.list(commands);
        }
        let groups = commands.chunk_by(|a, b| a.category == b.category);
        let group = |commands: &[CommandInfo]| {
            let category = commands.first().and_then(|command| command.category);
            format!("{}\n{}", heading(3, self.category(category)), self.list(commands))
        };
        groups.map(group).collect::<Vec<_>>().join("\n")
    }

    fn about(&self, command: &CommandInfo, inside: &[CommandInfo]) -> String {
        let texts = &self.texts;
        let mut text = command.long_description.unwrap_or(&command.description).to_owned();
        let mut section = |title: &str, body: String| {
            if !body.is_empty() {
                text.push_str(&format!("\n{}\n{body}", heading(3, title)));
            }
        };
        let codes = |calls: Vec<String>| calls.iter().map(code).collect::<Vec<_>>().join("\n");
        if inside.is_empty() {
            let usage = command.usage();
            let with_prefix = self.prefix.as_ref().filter(|_| command.prefix).map(|prefix| format!("{prefix}{usage}"));
            let slash = command.slash.then(|| format!("/{usage}"));
            section(&texts.usage, codes(slash.into_iter().chain(with_prefix).collect()));
        }
        section(&texts.subcommands, self.list(inside));
        let option = |option: &CommandOption| format!("{} {}", code(&option.name), option.description);
        section(&texts.options, command.options.iter().map(option).collect::<Vec<_>>().join("\n"));
        section(&texts.examples, codes(command.examples.iter().map(|text| self.call(command, text)).collect()));
        if let Some(prefix) = self.prefix.as_ref().filter(|_| command.prefix) {
            section(&texts.aliases, codes(command.aliases.iter().map(|name| format!("{prefix}{name}")).collect()));
        }
        let needed = command.permissions.map(admins_if_empty).unwrap_or_default();
        section(&texts.permissions, (texts.permission_names)(needed));
        section(&texts.bot_permissions, (texts.permission_names)(command.bot_permissions));
        if command.nsfw {
            text.push_str(&format!("\n{}", small(&texts.age_restricted)));
        }
        text
    }

    /// The message in the standard look.
    pub fn message(&self) -> CreateMessage {
        let mut panel = Container::new().child(format!("{}\n{}", heading(2, self.title()), self.text()));
        if self.pages > 1 {
            panel = panel.child(small(format!("{} / {}", self.page, self.pages)));
        }
        if let Some(color) = self.color {
            panel = panel.accent_color(color);
        }
        panel.children(self.controls.iter().cloned()).into()
    }
}

/// No permissions listed means only administrators.
fn admins_if_empty(needed: Permissions) -> Permissions {
    if needed.is_empty() { Permissions::ADMINISTRATOR } else { needed }
}

/// Leaves out the last lines if there are too many.
fn clip_lines(text: String) -> String {
    let Some((end, _)) = text.char_indices().nth(TEXT) else { return text };
    let text = text.get(..end).unwrap_or_default();
    format!("{}\n…", text.rsplit_once('\n').map_or(text, |(lines, _)| lines))
}

/// Shows what the bot can do
#[derive(Command)]
#[command(name = "help", prefix, hidden)]
struct ShowHelp {
    /// A command, a category or something to search for
    #[option(autocomplete = Topics)]
    topic: Option<String>,
}

impl<S: State> Run<S> for ShowHelp {
    async fn run(self, ctx: Context<S>) -> Result {
        show(&ctx, self.topic.as_deref().unwrap_or_default()).await
    }
}

struct Topics;

impl<S: State> Autocomplete<S> for Topics {
    async fn suggest(ctx: &AutocompleteContext<S>, input: &str) -> Result<Vec<CommandChoice>> {
        let commands = available(ctx).await?;
        let fitting = search(&commands, input.trim());
        Ok(fitting.into_iter().take(MENU).map(|command| CommandChoice::new(&*command.name, &*command.name)).collect())
    }
}

/// Answers with the help about a command, a category or whatever fits the text best. Empty text lists everything.
///
/// This is for a help command of your own. The plugin [`Help`] has to be there too.
pub async fn show<S: State>(ctx: &BaseContext<S>, topic: &str) -> Result {
    let (help, commands) = (help(ctx)?, available(ctx).await?);
    let view = find(&commands, topic.trim().trim_start_matches('/'));
    let message = build(ctx, &commands, view, 0).await?;
    let private = ctx.interaction().is_some() && !help.public;
    ctx.reply(if private { message.ephemeral() } else { message }).await?;
    Ok(())
}

fn help<S: State>(ctx: &BaseContext<S>) -> Result<&Help<S>> {
    ctx.client().extension::<Help<S>>().ok_or_else(|| "the plugin `Help` is not part of this bot".into())
}

/// What is shown. It is a part of custom IDs, so it can be anything a user comes up with.
#[derive(Clone, Debug, PartialEq)]
enum View {
    All,
    /// Empty for commands without a category. Long names are cut.
    Category(String),
    Command(String),
    Search(String),
}

impl fmt::Display for View {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::All => f.write_str("a"),
            Self::Category(name) => write!(f, "g{}", clip(name)),
            Self::Command(name) => write!(f, "c{name}"),
            Self::Search(text) => write!(f, "s{}", clip(text)),
        }
    }
}

impl FromStr for View {
    type Err = std::convert::Infallible;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let mut letters = text.chars();
        Ok(match (letters.next(), letters.as_str().to_owned()) {
            (Some('g'), name) => Self::Category(name),
            (Some('c'), name) => Self::Command(name),
            (Some('s'), text) => Self::Search(text),
            _ => Self::All,
        })
    }
}

/// Cuts text so that it fits into a custom ID, where some letters take three.
fn clip(text: &str) -> &str {
    let mut room = 50_usize;
    let end = text.char_indices().find_map(|(index, letter)| {
        let needed = if matches!(letter, ':' | '%') { 3 } else { letter.len_utf16() };
        let left = room.checked_sub(needed);
        room = left.unwrap_or_default();
        left.is_none().then_some(index)
    });
    end.and_then(|end| text.get(..end)).unwrap_or(text)
}

/// Every command and subcommand that the user can use here, sorted by category and name.
async fn available<S: State>(ctx: &BaseContext<S>) -> Result<Vec<CommandInfo>> {
    fn add<'a>(command: &'a CommandInfo, all: &mut Vec<&'a CommandInfo>) {
        all.push(command);
        command.subcommands.iter().for_each(|inside| add(inside, all));
    }

    let (client, guild) = (ctx.client(), ctx.guild_id());
    let has = ctx.permissions().await?;
    let place = match guild {
        Some(_) => InteractionContext::Guild,
        None => ctx.interaction().and_then(|interaction| interaction.context).unwrap_or(InteractionContext::BotDm),
    };
    let fits = |command: &CommandInfo| {
        command.kind == CommandType::Chat
            && !command.hidden
            && (command.guild.is_none() || command.guild == guild)
            && command.contexts.as_ref().is_none_or(|places| places.contains(&place))
            && (guild.is_none()
                || command.permissions.is_none_or(|needed| has.missing(admins_if_empty(needed)).is_empty()))
    };
    let mut off = BTreeSet::new();
    if let Some(switches) = client.extension::<Switches>() {
        for place in [Place::Everywhere, Place::Channel(ctx.channel_id())].into_iter().chain(guild.map(Place::Guild)) {
            off.extend(switches.off_in(place).await?);
        }
    }
    let show_if = &help(ctx)?.show_if;
    let mut all = Vec::new();
    client.commands().into_iter().for_each(|command| add(command, &mut all));
    let mut shown: Vec<CommandInfo> = Vec::new();
    for command in all.into_iter().filter(|command| fits(command)) {
        let mut shows = !off.contains(&command.name);
        if let Some(show_if) = show_if.as_ref().filter(|_| shows) {
            shows = show_if(ctx.clone(), command.clone()).await?;
        }
        // Without a group, what is in it does not work either.
        let in_shown =
            command.name.rsplit_once(' ').is_none_or(|(group, _)| shown.iter().any(|shown| shown.name == group));
        if shows && in_shown {
            shown.push(command.clone());
        }
    }
    shown.sort_by_key(|command| (command.category.is_none(), command.category));
    Ok(shown)
}

/// The commands that fit, the best first. All of them for empty text.
fn search<'a>(commands: &'a [CommandInfo], text: &str) -> Vec<&'a CommandInfo> {
    let text = text.to_lowercase();
    let rank = |command: &CommandInfo| {
        let names = || command.aliases.iter().copied().chain([&*command.name]).map(str::to_lowercase);
        let about = [Some(&*command.description), command.long_description, command.category];
        if names().any(|name| name.starts_with(&text)) {
            Some(0)
        } else if names().any(|name| name.contains(&text)) {
            Some(1)
        } else {
            about.into_iter().flatten().any(|about| about.to_lowercase().contains(&text)).then_some(2)
        }
    };
    let mut fitting: Vec<_> = commands.iter().filter_map(|command| Some((rank(command)?, command))).collect();
    fitting.sort_by_key(|&(rank, _)| rank);
    fitting.into_iter().map(|(_, command)| command).collect()
}

/// What the user most likely means.
fn find(commands: &[CommandInfo], topic: &str) -> View {
    if topic.is_empty() {
        return View::All;
    }
    let topic = topic.to_lowercase();
    let is = |name: &str| name.to_lowercase() == topic;
    if let Some(command) =
        commands.iter().find(|command| is(&command.name) || command.aliases.iter().any(|name| is(name)))
    {
        return View::Command(command.name.clone());
    }
    match commands.iter().filter_map(|command| command.category).find(|category| is(category)) {
        Some(category) => View::Category(category.to_owned()),
        None => View::Search(topic),
    }
}

/// Builds the message for a view. The page is counted from 0.
async fn build<S: State>(
    ctx: &BaseContext<S>,
    commands: &[CommandInfo],
    view: View,
    page: usize,
) -> Result<CreateMessage> {
    let help = help(ctx)?;
    let by = ctx.user().id;
    let prefix = ctx.client().prefixes_in(ctx.guild_id()).await.into_iter().next();
    let prefix = prefix.or_else(|| ctx.prefix().map(str::to_owned));
    let texts = (help.texts)(ctx.locale());
    let categories: BTreeSet<_> =
        commands.iter().map(|command| (command.category.is_none(), command.category)).collect();
    let name = |category: Option<&str>| clip(category.unwrap_or_default()).to_owned();
    let top = || commands.iter().filter(|command| !command.name.contains(' '));

    let about = match &view {
        View::Command(name) => commands.iter().find(|command| command.name == *name),
        _ => None,
    };
    // The command may have been there when the button was sent.
    let view = if about.is_none() && matches!(view, View::Command(_)) { View::All } else { view };
    let fitting: Vec<_> = match (&view, about) {
        (_, Some(command)) => {
            let start = format!("{} ", command.name);
            commands.iter().filter(|inside| inside.name.starts_with(&start)).collect()
        }
        (View::Category(wanted), _) => top().filter(|command| name(command.category) == clip(wanted)).collect(),
        (View::Search(text), _) => search(commands, text),
        _ => top().collect(),
    };
    let category = about.or(fitting.first().copied()).and_then(|command| command.category);
    let is_list = about.is_none();
    let pages = if is_list { fitting.len().div_ceil(PER_PAGE).max(1) } else { 1 };
    let page = page.min(pages - 1);
    let limit = if is_list { PER_PAGE } else { usize::MAX };
    let listed: Vec<_> = fitting.into_iter().skip(page * PER_PAGE).take(limit).cloned().collect();

    let mut controls = Vec::new();
    if matches!(view, View::All | View::Category(_)) && categories.len() > 1 {
        let option = |&(_, category): &(bool, Option<&'static str>)| {
            let label = category.unwrap_or(&texts.other).chars().take(100).collect::<String>();
            let chosen = matches!(&view, View::Category(wanted) if name(category) == clip(wanted));
            SelectOption::new(label, View::Category(name(category)).to_string()).selected(chosen)
        };
        let menu = Pick { by, menu: 0 }.string_select(categories.iter().take(MENU).map(option));
        controls.push(ActionRow::new([menu.placeholder(&*texts.pick_category)]));
    }
    if !listed.is_empty() {
        let option = |command: &CommandInfo| {
            let option = SelectOption::new(&*command.name, View::Command(command.name.clone()).to_string());
            if command.description.is_empty() { option } else { option.description(&*command.description) }
        };
        let menu = Pick { by, menu: 1 }.string_select(listed.iter().take(MENU).map(option));
        controls.push(ActionRow::new([menu.placeholder(&*texts.pick_command)]));
    }
    let button = |view: &View, page: usize, label: &str| {
        Turn { by, page, view: view.clone() }.button(label).style(ButtonStyle::Secondary)
    };
    let mut buttons = Vec::new();
    if view != View::All {
        let list = if about.is_some() && categories.len() > 1 { View::Category(name(category)) } else { View::All };
        buttons.push(button(&list, 0, &texts.back));
    }
    if pages > 1 {
        buttons.push(button(&view, page.saturating_sub(1), "◀").disabled(page == 0));
        buttons.push(button(&view, page + 1, "▶").disabled(page + 1 == pages));
    }
    if !buttons.is_empty() {
        controls.push(ActionRow::new(buttons));
    }

    let content = match (about, view) {
        (Some(command), _) => HelpContent::Command(Box::new(command.clone()), listed),
        (None, View::Category(_)) => HelpContent::Category(category, listed),
        (None, View::Search(text)) => HelpContent::Search(text, listed),
        (None, _) => HelpContent::All(listed),
    };
    Ok((help.render)(&HelpPage { content, page: page + 1, pages, prefix, texts, color: help.color, controls }))
}

/// Goes to another page, for the one who asked. Somebody else gets an answer of their own.
async fn go<S: State>(ctx: &ComponentContext<S>, by: UserId, view: View, page: usize) -> Result {
    let message = build(ctx, &available(ctx).await?, view, page).await?;
    if ctx.user().id == by {
        ctx.update(message).await
    } else {
        ctx.reply(message.ephemeral()).await?;
        Ok(())
    }
}

/// A button that leads to another page.
#[derive(Component)]
#[component("kido-help:{by}:{page}:{view}")]
struct Turn {
    by: UserId,
    page: usize,
    view: View,
}

impl<S: State> Run<S> for Turn {
    async fn run(self, ctx: ComponentContext<S>) -> Result {
        go(&ctx, self.by, self.view, self.page).await
    }
}

/// A menu of commands or categories.
#[derive(Component)]
#[component("kido-help-pick:{by}:{menu}")]
struct Pick {
    by: UserId,
    /// Keeps two menus in one message apart.
    menu: u8,
}

impl<S: State> Run<S> for Pick {
    async fn run(self, ctx: ComponentContext<S>) -> Result {
        let picked = ctx.values::<String>().into_iter().next().unwrap_or_default();
        go(&ctx, self.by, picked.parse().unwrap_or(View::All), 0).await
    }
}
