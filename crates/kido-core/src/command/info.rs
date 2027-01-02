use std::any::Any;
use std::fmt;
use std::sync::Arc;

use super::Command;
use crate::model::*;

/// Everything about a command, from [`BaseContext::command`](crate::context::BaseContext::command) and
/// [`Client::commands`](crate::client::Client::commands).
///
/// A subcommand has the settings of the command it belongs to, and its own on top.
#[derive(Clone)]
#[non_exhaustive]
pub struct CommandInfo {
    /// The full name, such as `ticket close`.
    pub name: String,
    /// Whether it is typed or in a menu.
    pub kind: CommandType,
    /// What it does, in one line. Empty for menus.
    pub description: String,
    /// What it does, in more words.
    pub long_description: Option<&'static str>,
    /// Where a list of commands shows it.
    pub category: Option<&'static str>,
    /// How to use it, without a prefix, such as `ban @mia spam`.
    pub examples: &'static [&'static str],
    /// Whether lists of commands leave it out.
    pub hidden: bool,
    /// Other names for the prefix version. For a subcommand, they follow the name of its command.
    pub aliases: &'static [&'static str],
    /// Names for the prefix version that stand for a whole subcommand.
    pub shortcuts: &'static [&'static str],
    /// Whether it works with a prefix.
    pub prefix: bool,
    /// Whether Discord shows it.
    pub slash: bool,
    /// The only guild it exists in, if it is not global.
    pub guild: Option<GuildId>,
    /// What users need by default. An empty value means administrators only.
    pub permissions: Option<Permissions>,
    /// What the bot needs.
    pub bot_permissions: Permissions,
    /// Where it can be used. `None` means everywhere.
    pub contexts: Option<Vec<InteractionContext>>,
    /// Whether it needs an age-restricted channel.
    pub nsfw: bool,
    /// Its options. Empty if it has subcommands.
    pub options: Vec<CommandOption>,
    /// Its subcommands and groups.
    pub subcommands: Vec<CommandInfo>,
    data: Vec<Arc<dyn Any + Send + Sync>>,
    /// What subcommands ask for beyond the whole command. Discord does not know about this.
    pub(crate) extra: Option<Box<Rules>>,
}

/// Who may use a command where.
#[derive(Clone, Debug, Default)]
pub(crate) struct Rules {
    pub permissions: Option<Permissions>,
    pub contexts: Option<Vec<InteractionContext>>,
    pub nsfw: bool,
}

impl Rules {
    /// Both together.
    fn and(&self, other: &Self) -> Self {
        // No permissions listed means only administrators.
        let listed = |permissions: Permissions| {
            if permissions.is_empty() { Permissions::ADMINISTRATOR } else { permissions }
        };
        Self {
            permissions: match (self.permissions, other.permissions) {
                (Some(one), Some(two)) => Some(listed(one) | listed(two)),
                (one, two) => one.or(two),
            },
            contexts: match (&self.contexts, &other.contexts) {
                (Some(one), Some(two)) => Some(one.iter().filter(|place| two.contains(place)).copied().collect()),
                (one, two) => one.as_ref().or(two.as_ref()).cloned(),
            },
            nsfw: self.nsfw || other.nsfw,
        }
    }
}

impl fmt::Debug for CommandInfo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CommandInfo").field("name", &self.name).finish_non_exhaustive()
    }
}

impl CommandInfo {
    /// What [`Command`] knows. The derive adds the rest.
    pub fn new<C: Command>() -> Self {
        let definition = C::definition();
        Self {
            name: definition.name,
            kind: definition.kind,
            description: definition.description,
            long_description: None,
            category: None,
            examples: &[],
            hidden: false,
            aliases: C::ALIASES,
            shortcuts: C::SHORTCUTS,
            prefix: C::PREFIX,
            slash: C::SLASH,
            guild: None,
            permissions: definition.default_member_permissions,
            bot_permissions: C::bot_permissions(),
            contexts: definition.contexts,
            nsfw: definition.nsfw,
            options: if C::DEPTH == 0 { definition.options } else { Vec::new() },
            subcommands: Vec::new(),
            data: Vec::new(),
            extra: None,
        }
    }

    /// The name without the command it belongs to.
    pub(crate) fn own_name(&self) -> &str {
        self.name.rsplit(' ').next().unwrap_or_default()
    }

    /// The value of this type from `#[command(data = …)]`, of this command or of the one it belongs to.
    pub fn data<T: 'static>(&self) -> Option<&T> {
        self.data.iter().find_map(|data| data.downcast_ref())
    }

    /// Adds a value for [`data`](Self::data).
    pub fn add_data<T: Send + Sync + 'static>(&mut self, data: T) {
        self.data.push(Arc::new(data));
    }

    /// How to use it, without a prefix, such as `ban <user> [reason]`.
    pub fn usage(&self) -> String {
        let mut usage = self.name.clone();
        for option in &self.options {
            let (open, close) = if option.required { ("<", ">") } else { ("[", "]") };
            usage.extend([" ", open, &option.name, close]);
        }
        usage
    }

    /// Gives subcommands what they have from this one.
    pub(crate) fn hand_down(&mut self) {
        let rules = self.rules();
        for child in &mut self.subcommands {
            child.name = format!("{} {}", self.name, child.name);
            child.category = child.category.or(self.category);
            child.hidden |= self.hidden;
            let own = child.rules();
            let has_own = own.permissions.is_some() || own.contexts.is_some() || own.nsfw;
            child.extra = match &self.extra {
                Some(extra) => Some(Box::new(extra.and(&own))),
                None => has_own.then(|| Box::new(own.clone())),
            };
            Rules { permissions: child.permissions, contexts: child.contexts, nsfw: child.nsfw } = rules.and(&own);
            child.bot_permissions |= self.bot_permissions;
            (child.prefix, child.slash, child.guild) = (self.prefix, self.slash, self.guild);
            child.data.extend(self.data.iter().cloned());
            child.hand_down();
        }
    }

    /// Who may use it where.
    pub(crate) fn rules(&self) -> Rules {
        Rules { permissions: self.permissions, contexts: self.contexts.clone(), nsfw: self.nsfw }
    }

    /// Goes down to a subcommand.
    pub(crate) fn find(&self, full_name: &str) -> Option<&Self> {
        if self.name == full_name {
            return Some(self);
        }
        self.subcommands.iter().find_map(|child| child.find(full_name))
    }
}
