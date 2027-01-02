//! Slash commands, context menu commands and their options.
//!
//! Use the `Command` and `Choice` derives from the `kido` crate instead of implementing these traits.

mod info;
mod suggest;
mod typed;

use std::sync::Arc;

use serde_json::Value;

use crate::Result;
use crate::context::AutocompleteContext;
use crate::denied::Problem;
use crate::handler::{Handler, State, kind};
use crate::model::*;
pub use info::CommandInfo;
pub(crate) use info::Rules;
pub(crate) use suggest::Typing;
pub use suggest::{Remembered, Settled, best_matches};
#[doc(hidden)]
pub use typed::read_text;
pub use typed::{CodeBlock, WebAddress};

/// A command. Written by `#[derive(Command)]`.
pub trait Command: Handler<Kind = kind::Command> {
    /// Name users type or click.
    const NAME: &'static str;
    /// Other names for the prefix version.
    const ALIASES: &'static [&'static str] = &[];
    /// Names for the prefix version that stand for a whole subcommand, such as `pb` for `purge bots`.
    const SHORTCUTS: &'static [&'static str] = &[];
    /// Whether the command can also be used with a prefix.
    const PREFIX: bool = false;
    /// Whether Discord knows the command, so that it can be used with a slash or in a menu.
    const SLASH: bool = true;
    /// How many levels of subcommands it has.
    const DEPTH: u8 = 0;
    /// Whether it has settings that Discord only allows on whole commands, not on subcommands.
    #[doc(hidden)]
    const TOP_LEVEL: bool = false;
    /// Characters that count towards the 8000 of a command.
    #[doc(hidden)]
    const SIZE: usize = 0;

    /// What Discord gets to know about the command.
    fn definition() -> ApplicationCommand;
    /// The same, with what Discord does not want to know.
    fn info() -> CommandInfo {
        CommandInfo::new::<Self>()
    }
    /// Reads the options a user filled in.
    fn parse(options: Options<'_>) -> Result<Self, OptionError>;
}

/// Suggestions for the options of a command. Written by `#[derive(Command)]`.
pub trait Complete<S: State>: Command {
    /// Suggestions for the option the user is typing in.
    fn complete(ctx: AutocompleteContext<S>) -> impl Future<Output = Result<Vec<CommandChoice>>> + Send {
        let _ = ctx;
        async { Ok(Vec::new()) }
    }
}

/// Suggestions for one option, used as `#[option(autocomplete = Cities)]`.
///
/// ```
/// use kido_core::Result;
/// use kido_core::command::Autocomplete;
/// use kido_core::context::AutocompleteContext;
/// use kido_core::handler::State;
/// use kido_core::model::CommandChoice;
///
/// struct Cities;
///
/// impl<S: State> Autocomplete<S> for Cities {
///     async fn suggest(_: &AutocompleteContext<S>, input: &str) -> Result<Vec<CommandChoice>> {
///         let cities = ["Dhaka", "Osaka", "Oslo"];
///         Ok(cities.iter().filter(|city| city.starts_with(input)).map(|&city| CommandChoice::new(city, city)).collect())
///     }
/// }
/// ```
pub trait Autocomplete<S: State>: 'static {
    /// Suggestions for what the user typed so far. Discord shows the first 25.
    fn suggest(ctx: &AutocompleteContext<S>, input: &str) -> impl Future<Output = Result<Vec<CommandChoice>>> + Send;
}

/// Options as a user filled them in.
#[derive(Clone, Copy, Debug)]
pub struct Options<'a> {
    pub(crate) options: &'a [CommandDataOption],
    pub(crate) resolved: &'a ResolvedData,
    pub(crate) target: Option<AnyId>,
}

impl<'a> Options<'a> {
    pub(crate) fn new(data: &'a CommandData) -> Self {
        Self { options: &data.options, resolved: &data.resolved, target: data.target_id }
    }

    /// Reads an option.
    pub fn get<T: OptionValue>(&self, name: &'static str) -> Result<T, OptionError> {
        let value = self.options.iter().find(|option| option.name == name).and_then(|option| option.value.as_ref());
        match value {
            Some(value) => T::try_read(value, self.resolved).map_err(|wrong| OptionError {
                name,
                problem: "has an unexpected value",
                wrong: (wrong != Problem::Unexpected).then(|| Box::new(wrong)),
            }),
            None => T::missing().ok_or(OptionError { name, problem: "is missing", wrong: None }),
        }
    }

    /// Reads an option whose name is only known while the bot runs. `None` if it is not there or has another
    /// type.
    pub fn find<T: OptionValue>(&self, name: &str) -> Option<T> {
        let option = self.options.iter().find(|option| option.name == name)?;
        T::read(option.value.as_ref()?, self.resolved)
    }

    /// The chosen subcommand or group.
    pub fn subcommand(&self) -> Option<(&'a str, Options<'a>)> {
        use CommandOptionType::{SubCommand, SubCommandGroup};
        let chosen = self.options.iter().find(|option| matches!(option.kind, SubCommand | SubCommandGroup))?;
        Some((&chosen.name, Options { options: &chosen.options, ..*self }))
    }

    /// What a context menu command was used on.
    pub fn target<T: MenuTarget>(&self) -> Result<T, OptionError> {
        let target = self.target.and_then(|id| T::read(id, self.resolved));
        target.ok_or(OptionError { name: "target", problem: "is missing", wrong: None })
    }

    pub(crate) fn focused(&self) -> Option<&'a CommandDataOption> {
        self.options.iter().find(|option| option.focused)
    }
}

/// An option Discord sent does not fit the command, usually because the command was changed and
/// Discord still shows the old version.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
#[error("the option `{name}` {problem}")]
pub struct OptionError {
    pub(crate) name: &'static str,
    pub(crate) problem: &'static str,
    /// What the user typed wrong.
    pub(crate) wrong: Option<Box<Problem>>,
}

impl OptionError {
    /// No known subcommand was chosen.
    pub const SUBCOMMAND: Self = Self { name: "subcommand", problem: "is missing or unknown", wrong: None };
}

/// A type that can be used as a command option.
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot be a command option",
    label = "not an option type",
    note = "options can be `String`, integers, `f64`, `bool`, `User`, `Member`, `Channel`, `Role`, `Mentionable`, \
            `Attachment`, their IDs, `Duration`, `Timestamp`, enums with `#[derive(Choice)]`, your types with \
            `#[derive(TextOption)]`, and `Vec` or `Option` of any of these"
)]
pub trait OptionValue: Sized + Send + 'static {
    /// The option type users see.
    const KIND: CommandOptionType;
    /// Whether the option has to be filled in.
    const REQUIRED: bool = true;
    /// Characters of its choices.
    #[doc(hidden)]
    const SIZE: usize = 0;

    /// Adds limits and choices that follow from the type.
    fn describe(option: &mut CommandOption) {
        let _ = option;
    }
    /// Reads the value Discord sent.
    fn read(value: &Value, resolved: &ResolvedData) -> Option<Self>;
    /// Like [`read`](Self::read), and tells the user what is wrong with their text.
    fn try_read(value: &Value, resolved: &ResolvedData) -> Result<Self, Problem> {
        Self::read(value, resolved).ok_or(Problem::Unexpected)
    }
    /// The value when the option was left out.
    fn missing() -> Option<Self> {
        None
    }
}

impl<T: OptionValue> OptionValue for Option<T> {
    const KIND: CommandOptionType = T::KIND;
    const REQUIRED: bool = false;
    const SIZE: usize = T::SIZE;

    fn describe(option: &mut CommandOption) {
        T::describe(option);
    }

    fn read(value: &Value, resolved: &ResolvedData) -> Option<Self> {
        T::read(value, resolved).map(Some)
    }

    fn try_read(value: &Value, resolved: &ResolvedData) -> Result<Self, Problem> {
        T::try_read(value, resolved).map(Some)
    }

    fn missing() -> Option<Self> {
        Some(None)
    }
}

impl OptionValue for String {
    const KIND: CommandOptionType = CommandOptionType::String;

    fn read(value: &Value, _: &ResolvedData) -> Option<Self> {
        value.as_str().map(str::to_owned)
    }
}

impl OptionValue for bool {
    const KIND: CommandOptionType = CommandOptionType::Boolean;

    fn read(value: &Value, _: &ResolvedData) -> Option<Self> {
        value.as_bool()
    }
}

impl OptionValue for f64 {
    const KIND: CommandOptionType = CommandOptionType::Number;

    fn read(value: &Value, _: &ResolvedData) -> Option<Self> {
        value.as_f64()
    }
}

/// Discord's integers are limited to what a double can hold.
const MAX_INTEGER: i64 = (1 << 53) - 1;

macro_rules! integers {
    ($($ty:ty),*) => {$(
        impl OptionValue for $ty {
            const KIND: CommandOptionType = CommandOptionType::Integer;

            fn describe(option: &mut CommandOption) {
                option.min_value = i64::try_from(<$ty>::MIN).ok().filter(|&min| min > -MAX_INTEGER).map(Number::Integer);
                option.max_value = i64::try_from(<$ty>::MAX).ok().filter(|&max| max < MAX_INTEGER).map(Number::Integer);
            }

            fn read(value: &Value, _: &ResolvedData) -> Option<Self> {
                value.as_i64()?.try_into().ok()
            }
        }
    )*};
}

integers!(u8, u16, u32, u64, i8, i16, i32, i64);

macro_rules! entities {
    ($($kind:ident: $id:ty => $ty:ty, |$key:ident, $resolved:ident| $find:expr;)*) => {$(
        impl OptionValue for $id {
            const KIND: CommandOptionType = CommandOptionType::$kind;

            fn read(value: &Value, _: &ResolvedData) -> Option<Self> {
                value.as_str()?.parse().ok()
            }
        }

        impl OptionValue for $ty {
            const KIND: CommandOptionType = CommandOptionType::$kind;

            fn read(value: &Value, $resolved: &ResolvedData) -> Option<Self> {
                let $key = value.as_str()?.parse().ok()?;
                $find
            }
        }
    )*};
}

entities! {
    User: UserId => User, |id, resolved| resolved.users.get(&id).cloned();
    Channel: ChannelId => Channel, |id, resolved| resolved.channels.get(&id).cloned();
    Role: RoleId => Role, |id, resolved| resolved.roles.get(&id).cloned();
    Attachment: AttachmentId => Attachment, |id, resolved| resolved.attachments.get(&id).cloned();
}

/// A member with their user filled in. Discord leaves out members that are not in the guild.
impl OptionValue for Member {
    const KIND: CommandOptionType = CommandOptionType::User;

    fn read(value: &Value, resolved: &ResolvedData) -> Option<Self> {
        resolved.member(value.as_str()?.parse().ok()?)
    }
}

/// A user or role picked in one option.
#[derive(Clone, Debug, PartialEq)]
pub enum Mentionable {
    /// A user, with their member data if they are in the guild.
    User(Box<User>, Option<Box<Member>>),
    /// A role.
    Role(Box<Role>),
}

impl Mentionable {
    pub(crate) fn find(id: AnyId, resolved: &ResolvedData) -> Option<Self> {
        let user = resolved.users.get(&UserId::new(id.get())).map(|user| {
            let member = resolved.member(user.id).map(Box::new);
            Self::User(Box::new(user.clone()), member)
        });
        let role = || resolved.roles.get(&RoleId::new(id.get())).cloned().map(Box::new).map(Self::Role);
        user.or_else(role)
    }
}

impl OptionValue for Mentionable {
    const KIND: CommandOptionType = CommandOptionType::Mentionable;

    fn read(value: &Value, resolved: &ResolvedData) -> Option<Self> {
        Self::find(value.as_str()?.parse().ok()?, resolved)
    }
}

impl ResolvedData {
    /// A member with their user, which Discord sends separately.
    pub fn member(&self, id: UserId) -> Option<Member> {
        let mut member = self.members.get(&id)?.clone();
        member.user = self.users.get(&id).cloned().map(Arc::new);
        Some(member)
    }
}

/// What a context menu command can be used on.
#[diagnostic::on_unimplemented(
    message = "a context menu command cannot be used on `{Self}`",
    note = "use `struct Name(User)`, `struct Name(Member)` or `struct Name(Message)`"
)]
pub trait MenuTarget: Sized + Send + 'static {
    /// The menu it shows up in.
    const KIND: CommandType;
    /// Finds the target in the data of the interaction.
    fn read(id: AnyId, resolved: &ResolvedData) -> Option<Self>;
}

impl MenuTarget for User {
    const KIND: CommandType = CommandType::User;

    fn read(id: AnyId, resolved: &ResolvedData) -> Option<Self> {
        resolved.users.get(&UserId::new(id.get())).cloned()
    }
}

impl MenuTarget for Member {
    const KIND: CommandType = CommandType::User;

    fn read(id: AnyId, resolved: &ResolvedData) -> Option<Self> {
        resolved.member(UserId::new(id.get()))
    }
}

impl MenuTarget for Message {
    const KIND: CommandType = CommandType::Message;

    fn read(id: AnyId, resolved: &ResolvedData) -> Option<Self> {
        resolved.messages.get(&MessageId::new(id.get())).cloned()
    }
}

/// An enum whose variants are offered as choices. Written by `#[derive(Choice)]`.
///
/// It works as a command option, in string selects and in modals.
pub trait Choice: Sized + Send + 'static {
    /// Every choice, with its name and value.
    fn choices() -> Vec<CommandChoice>;
    /// The value sent to Discord.
    fn value(&self) -> &'static str;
    /// Finds the variant for a value.
    fn from_value(value: &str) -> Option<Self>;
}

/// Checks what a derive cannot see: limits that depend on several types together.
pub(crate) fn check(command: &ApplicationCommand) -> Result<(), String> {
    /// Returns the characters Discord counts.
    fn options(path: &str, list: &[CommandOption]) -> Result<usize, String> {
        if list.len() > 25 {
            return Err(format!("`{path}` has {} options, the limit is 25", list.len()));
        }
        let mut total = 0;
        for (index, option) in list.iter().enumerate() {
            let path = format!("{path} {}", option.name);
            if list.iter().take(index).any(|other| other.name == option.name) {
                return Err(format!("`{path}` exists twice"));
            }
            if option.choices.len() > 25 {
                return Err(format!(
                    "`{path}` has {} choices, the limit is 25; use autocomplete instead",
                    option.choices.len()
                ));
            }
            if option.autocomplete && !option.choices.is_empty() {
                return Err(format!("`{path}` has choices, so it cannot use autocomplete"));
            }
            let choices = option.choices.iter().map(|choice| {
                let value = if let ChoiceValue::String(value) = &choice.value { count(value) } else { 0 };
                count(&choice.name) + value
            });
            total += count(&option.name) + count(&option.description) + choices.sum::<usize>();
            total += options(&path, &option.options)?;
        }
        Ok(total)
    }
    fn count(text: &str) -> usize {
        text.chars().count()
    }

    let total = count(&command.name) + count(&command.description) + options(&command.name, &command.options)?;
    if total > 8000 {
        return Err(format!(
            "`{}` has {total} characters of names, descriptions and values, the limit is 8000",
            command.name
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn data() -> CommandData {
        serde_json::from_value(json!({
            "id": "1", "name": "x", "type": 1,
            "resolved": {
                "users": { "5": { "id": "5", "username": "mia" }, "6": { "id": "6", "username": "bot" } },
                "members": { "5": { "nick": "Mia" } },
                "roles": { "7": { "id": "7", "name": "mod" } },
            },
            "options": [
                { "name": "user", "type": 6, "value": "5" },
                { "name": "outsider", "type": 6, "value": "6" },
                { "name": "count", "type": 4, "value": 300 },
                { "name": "ratio", "type": 10, "value": 2 },
                { "name": "who", "type": 9, "value": "7" },
            ],
        }))
        .unwrap()
    }

    #[test]
    fn reads_options_by_type() {
        let data = data();
        let options = Options::new(&data);
        assert_eq!(options.get::<User>("user").unwrap().username, "mia");
        let member: Member = options.get("user").unwrap();
        assert_eq!((member.nick.as_deref(), member.user.unwrap().id), (Some("Mia"), UserId::new(5)));
        assert_eq!(options.get::<UserId>("user").unwrap(), UserId::new(5));
        assert_eq!(options.get::<f64>("ratio").unwrap(), 2.0);
        assert!(matches!(options.get::<Mentionable>("who").unwrap(), Mentionable::Role(role) if role.name == "mod"));
        assert_eq!(options.get::<Option<String>>("reason").unwrap(), None);
    }

    #[test]
    fn odd_input_is_an_error() {
        let data = data();
        let options = Options::new(&data);
        assert_eq!(options.get::<String>("reason").unwrap_err().to_string(), "the option `reason` is missing");
        for error in [
            options.get::<u8>("count").unwrap_err(),
            options.get::<Member>("outsider").unwrap_err(),
            options.get::<Option<User>>("who").unwrap_err(),
        ] {
            assert_eq!(error.problem, "has an unexpected value");
        }
        assert!(options.subcommand().is_none());
        assert!(options.target::<User>().is_err());
    }

    #[test]
    fn integer_types_limit_what_can_be_entered() {
        let limits = |describe: fn(&mut CommandOption)| {
            let mut option = CommandOption::default();
            describe(&mut option);
            (option.min_value, option.max_value)
        };
        assert_eq!(limits(u8::describe), (Some(Number::Integer(0)), Some(Number::Integer(255))));
        assert_eq!(limits(u64::describe), (Some(Number::Integer(0)), None));
        assert_eq!(limits(i64::describe), (None, None));
    }

    #[test]
    fn finds_mistakes_across_types() {
        let option = |name: &str| CommandOption { name: name.into(), ..Default::default() };
        let command = |options| ApplicationCommand { name: "x".into(), options, ..Default::default() };
        assert_eq!(check(&command(vec![option("a"), option("b")])), Ok(()));
        assert_eq!(check(&command(vec![option("a"), option("a")])).unwrap_err(), "`x a` exists twice");
        assert!(check(&command((0..26).map(|index| option(&index.to_string())).collect())).is_err());
        let long = CommandOption { description: "d".repeat(8000), ..option("a") };
        assert!(check(&command(vec![long])).unwrap_err().contains("8000"));
    }
}
