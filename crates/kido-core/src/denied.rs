//! Why a command, component or modal did not run.
//!
//! The user is told in English. [`ClientBuilder::on_denied`](crate::client::ClientBuilder::on_denied) replaces
//! that, for other words, another language or another look.

use std::fmt;
use std::time::Duration;

use crate::model::{Number, Permissions, RoleId, SkuId};
use crate::monitor::ErrorCode;

/// Why something did not run. As text, it is what users see by default.
///
/// Middleware gives a reason with [`BaseContext::deny`](crate::context::BaseContext::deny).
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Denied {
    /// It only works in servers.
    GuildOnly,
    /// It is for the owners of the bot.
    OwnerOnly,
    /// The command does not exist in this kind of place, such as direct messages.
    WrongPlace,
    /// The command needs an age-restricted channel.
    AgeRestricted,
    /// The user does not have these permissions.
    UserPermissions(Permissions),
    /// The bot does not have these permissions.
    BotPermissions(Permissions),
    /// The user does not have this role.
    Role(RoleId),
    /// Neither the user nor the server has bought this.
    NotPremium(SkuId),
    /// It is not for this user or place, as [`Not`](crate::middleware::Not) says.
    NotAllowed,
    /// The button, menu or form is for somebody else.
    NotYours,
    /// The same thing is still running for the user or the server.
    Running,
    /// The user may not act on somebody whose highest role is not below their own.
    TargetAboveUser,
    /// The bot may not do that either.
    TargetAboveBot,
    /// It was used too often. This is how long to wait.
    Cooldown(Duration),
    /// A prefix command was used without one of its subcommands. These are the full names.
    UnknownSubcommand(Vec<String>),
    /// An argument of a prefix command does not fit, or the text of an option that stands for something else.
    BadOption {
        /// How to use the command, such as `ban <user> [reason]`.
        usage: String,
        /// The name of the option.
        option: String,
        /// What is wrong with it.
        problem: Problem,
    },
    /// The command is switched off here.
    Disabled,
    /// Nothing handles this button, menu or form anymore, or it is from an older version of the bot.
    Expired,
    /// The handler ran longer than it may.
    TimedOut,
    /// The answer should be a direct message, which the user does not accept.
    NoDirectMessages,
    /// The handler failed. The error is in the log under this code, and [`ClientBuilder::on_error`](crate::client::ClientBuilder::on_error) has it.
    Failed(ErrorCode),
    /// A reason of your own.
    Custom(String),
}

/// What is wrong with an argument of a prefix command.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Problem {
    /// It was left out.
    Missing,
    /// There is no such user, role or channel here, or the user cannot see it.
    NotFound,
    /// It is not a user.
    NotAUser,
    /// It is not a role.
    NotARole,
    /// It is not a channel.
    NotAChannel,
    /// It is neither a user nor a role.
    NotMentionable,
    /// It is not a whole number.
    NotAnInteger,
    /// It is not a number.
    NotANumber,
    /// It is not yes or no.
    NotABool,
    /// It is not one of these choices.
    NotAChoice(Vec<String>),
    /// The number is less than this.
    TooSmall(Number),
    /// The number is greater than this.
    TooLarge(Number),
    /// The text has fewer characters than this.
    TooShort(u32),
    /// The text has more characters than this.
    TooLong(u32),
    /// It has another type than the option, usually because the command was changed.
    Unexpected,
    /// Something else, such as a text that [`OptionValue`](crate::command::OptionValue) could not read.
    Custom(String),
}

impl Problem {
    /// Whether the word is something else entirely, and not just a bad value.
    pub(crate) fn is_other_kind(&self) -> bool {
        use Problem::*;
        matches!(
            self,
            NotAUser | NotARole | NotAChannel | NotMentionable | NotAnInteger | NotANumber | NotABool | NotAChoice(_)
        )
    }
}

impl fmt::Display for Denied {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::GuildOnly => f.write_str("This only works in a server."),
            Self::OwnerOnly => f.write_str("Only the owner of this bot can do that."),
            Self::WrongPlace => f.write_str("This command cannot be used here."),
            Self::AgeRestricted => f.write_str("This command only works in age-restricted channels."),
            Self::UserPermissions(missing) => write!(f, "You need these permissions: {}.", missing.names()),
            Self::BotPermissions(missing) => write!(f, "I need these permissions: {}.", missing.names()),
            Self::Role(role) => write!(f, "You need the role <@&{role}>."),
            Self::NotPremium(_) => f.write_str("This is a premium feature."),
            Self::NotAllowed => f.write_str("You cannot use this here."),
            Self::NotYours => f.write_str("This is not for you."),
            Self::Running => f.write_str("This is still running. Wait until it is done."),
            Self::TargetAboveUser => f.write_str("You can only do this to members whose highest role is below yours."),
            Self::TargetAboveBot => f.write_str("I can only do this to members whose highest role is below mine."),
            Self::Cooldown(wait) => match wait.as_secs_f64().ceil() {
                1.0 => f.write_str("Try again in 1 second."),
                seconds => write!(f, "Try again in {seconds} seconds."),
            },
            Self::UnknownSubcommand(names) => write!(f, "Use one of these: `{}`.", names.join("`, `")),
            Self::BadOption { usage, option, problem } => write!(f, "`{option}` {problem}.\nUsage: `{usage}`"),
            Self::Disabled => f.write_str("This command is switched off here."),
            Self::Expired => f.write_str("This menu has expired."),
            Self::TimedOut => f.write_str("This took too long."),
            Self::NoDirectMessages => {
                f.write_str("I cannot send you a direct message. Allow them in the privacy settings of this server.")
            }
            Self::Failed(code) => write!(f, "Something went wrong. Error code: `{code}`"),
            Self::Custom(reason) => f.write_str(reason),
        }
    }
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing => f.write_str("is missing"),
            Self::NotFound => f.write_str("was not found"),
            Self::NotAUser => f.write_str("has to be a user"),
            Self::NotARole => f.write_str("has to be a role"),
            Self::NotAChannel => f.write_str("has to be a channel"),
            Self::NotMentionable => f.write_str("has to be a user or role"),
            Self::NotAnInteger => f.write_str("has to be a whole number"),
            Self::NotANumber => f.write_str("has to be a number"),
            Self::NotABool => f.write_str("has to be yes or no"),
            Self::NotAChoice(choices) => write!(f, "has to be one of: {}", choices.join(", ")),
            Self::TooSmall(min) => write!(f, "has to be at least {min}"),
            Self::TooLarge(max) => write!(f, "has to be at most {max}"),
            Self::TooShort(min) => write!(f, "needs at least {min} characters"),
            Self::TooLong(max) => write!(f, "can have at most {max} characters"),
            Self::Unexpected => f.write_str("has an unexpected value"),
            Self::Custom(problem) => f.write_str(problem),
        }
    }
}

impl From<String> for Denied {
    fn from(reason: String) -> Self {
        Self::Custom(reason)
    }
}

impl From<&str> for Denied {
    fn from(reason: &str) -> Self {
        Self::Custom(reason.to_owned())
    }
}
