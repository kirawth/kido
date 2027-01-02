use std::collections::{BTreeMap, HashMap};
use std::fmt;

use super::ClientError;
use super::routes::Routes;
use crate::http::{Http, HttpError};
use crate::model::query::{ListApplicationCommandsQuery, ListGuildApplicationCommandsQuery};
use crate::model::*;

/// What registering would change in one place. Written out, it is a list with `+`, `~` and `-`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct CommandChanges {
    /// The guild, or `None` for global commands.
    pub guild: Option<GuildId>,
    /// Commands that Discord does not know yet.
    pub added: Vec<String>,
    /// Commands that differ from what Discord knows.
    pub changed: Vec<String>,
    /// Commands that the bot no longer has. Registering deletes them.
    pub removed: Vec<String>,
}

impl CommandChanges {
    /// Whether everything is up to date.
    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.changed.is_empty() && self.removed.is_empty()
    }
}

impl fmt::Display for CommandChanges {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.guild {
            Some(guild) => write!(f, "in the server {guild}:")?,
            None => f.write_str("everywhere:")?,
        }
        if self.is_empty() {
            return f.write_str(" nothing changes");
        }
        for (sign, names) in [('+', &self.added), ('~', &self.changed), ('-', &self.removed)] {
            for name in names {
                write!(f, "\n  {sign} {name}")?;
            }
        }
        Ok(())
    }
}

/// IDs of registered commands by where they are and how they are called.
pub(super) type CommandIds = HashMap<Option<GuildId>, HashMap<String, CommandId>>;

/// Where and how to register.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Target {
    /// Gets the global commands instead.
    pub dev_guild: Option<GuildId>,
    /// Loses copies of global commands that an earlier start left there.
    pub clean: Option<GuildId>,
    /// Whether guilds keep commands that the bot does not have, because it makes some while it runs.
    pub keep_others: bool,
}

/// What a place should have and what it has.
struct Plan {
    commands: Vec<ApplicationCommand>,
    known: Vec<ApplicationCommand>,
    changes: CommandChanges,
}

async fn plan<S>(
    http: &Http,
    application: ApplicationId,
    routes: &Routes<S>,
    target: Target,
) -> Result<Vec<Plan>, HttpError> {
    let mut places: BTreeMap<Option<GuildId>, Vec<ApplicationCommand>> = BTreeMap::new();
    if target.clean.is_some() {
        places.entry(target.clean).or_default();
    }
    for route in routes.commands.values() {
        // Also without commands, because there may be old ones to delete.
        let commands = places.entry(route.guild.or(target.dev_guild)).or_default();
        if route.slash {
            commands.push(route.definition.clone());
        }
    }
    let mut plans = Vec::new();
    for (guild, mut commands) in places {
        commands.sort_by(|a, b| a.name.cmp(&b.name));
        let known = known(http, application, guild).await?;
        let entry_point = |command: &&ApplicationCommand| command.kind == CommandType::PrimaryEntryPoint;
        if commands.iter().find(entry_point).is_none() {
            // Discord makes one for apps with an Activity. Leaving it out would delete it.
            commands.extend(known.iter().find(entry_point).cloned());
        }
        let others = known.iter().filter(|known| twin(known, &commands).is_none());
        let others: Vec<_> = others.cloned().collect();
        let mut changes = CommandChanges { guild, ..Default::default() };
        for command in &commands {
            match twin(command, &known) {
                None => changes.added.push(command.name.clone()),
                Some(twin) if normal(command) != normal(twin) => changes.changed.push(command.name.clone()),
                Some(_) => {}
            }
        }
        if target.keep_others && guild.is_some() && guild != target.clean {
            commands.extend(others);
        } else {
            changes.removed = others.into_iter().map(|command| command.name).collect();
        }
        plans.push(Plan { commands, known, changes });
    }
    Ok(plans)
}

async fn known(
    http: &Http,
    application: ApplicationId,
    guild: Option<GuildId>,
) -> Result<Vec<ApplicationCommand>, HttpError> {
    match guild {
        None => {
            let query = ListApplicationCommandsQuery::new().with_localizations(true);
            http.list_application_commands(application).query(query).await
        }
        Some(guild) => {
            let query = ListGuildApplicationCommandsQuery::new().with_localizations(true);
            http.list_guild_application_commands(application, guild).query(query).await
        }
    }
}

/// The IDs of what is registered in one place.
pub(super) async fn ids(
    http: &Http,
    application: ApplicationId,
    guild: Option<GuildId>,
) -> Result<HashMap<String, CommandId>, HttpError> {
    Ok(by_name(known(http, application, guild).await?))
}

fn by_name(commands: Vec<ApplicationCommand>) -> HashMap<String, CommandId> {
    // Only what is typed can be mentioned.
    let typed = commands.into_iter().filter(|command| command.kind == CommandType::Chat);
    typed.filter_map(|command| Some((command.name, command.id?))).collect()
}

/// Says what [`register`] would do.
pub(super) async fn changes<S>(
    http: &Http,
    application: ApplicationId,
    routes: &Routes<S>,
    target: Target,
) -> Result<Vec<CommandChanges>, HttpError> {
    Ok(plan(http, application, routes, target).await?.into_iter().map(|plan| plan.changes).collect())
}

/// Tells Discord about the bot's commands. Uploads only where something changed.
pub(super) async fn register<S>(
    http: &Http,
    application: ApplicationId,
    routes: &Routes<S>,
    target: Target,
) -> Result<CommandIds, ClientError> {
    let failed = |source| ClientError::Http { doing: "register commands", source };
    let mut ids = HashMap::new();
    for Plan { commands, known, changes } in plan(http, application, routes, target).await.map_err(failed)? {
        let guild = changes.guild;
        if changes.is_empty() {
            tracing::debug!(?guild, "commands are up to date");
            ids.insert(guild, by_name(known));
            continue;
        }
        let registered = match guild {
            None => http.set_application_commands(application, &commands).await,
            Some(guild) => http.set_guild_application_commands(application, guild, &commands).await,
        };
        ids.insert(guild, by_name(registered.map_err(failed)?));
        let CommandChanges { added, changed, removed, .. } = changes;
        tracing::info!(?guild, count = commands.len(), ?added, ?changed, ?removed, "registered commands");
    }
    Ok(ids)
}

fn twin<'a>(command: &ApplicationCommand, others: &'a [ApplicationCommand]) -> Option<&'a ApplicationCommand> {
    others.iter().find(|other| other.kind == command.kind && other.name == command.name)
}

/// Only what a bot can set, with Discord's defaults filled in the same way on both sides.
fn normal(command: &ApplicationCommand) -> ApplicationCommand {
    ApplicationCommand {
        kind: command.kind,
        name: command.name.clone(),
        name_localizations: filled(&command.name_localizations),
        description: command.description.clone(),
        description_localizations: filled(&command.description_localizations),
        options: command.options.iter().map(normal_option).collect(),
        default_member_permissions: command.default_member_permissions,
        contexts: command.contexts.as_ref().map(|contexts| sorted(contexts, |&context| context.into())),
        integration_types: match sorted(&command.integration_types, |&kind| kind.into()) {
            kinds if kinds.is_empty() => vec![InstallationKind::GuildInstall],
            kinds => kinds,
        },
        nsfw: command.nsfw,
        handler: command.handler,
        ..Default::default()
    }
}

fn normal_option(option: &CommandOption) -> CommandOption {
    CommandOption {
        name_localizations: filled(&option.name_localizations),
        description_localizations: filled(&option.description_localizations),
        channel_types: sorted(&option.channel_types, |&kind| kind.into()),
        choices: option.choices.iter().map(normal_choice).collect(),
        min_value: option.min_value.map(whole),
        max_value: option.max_value.map(whole),
        options: option.options.iter().map(normal_option).collect(),
        item: None,
        ..option.clone()
    }
}

fn normal_choice(choice: &CommandChoice) -> CommandChoice {
    let value = match choice.value {
        ChoiceValue::Float(value) if value.fract() == 0.0 => ChoiceValue::Integer(value as i64),
        _ => choice.value.clone(),
    };
    CommandChoice { name: choice.name.clone(), name_localizations: filled(&choice.name_localizations), value }
}

/// Discord writes 1.0 as 1.
fn whole(number: Number) -> Number {
    match number {
        Number::Float(value) if value.fract() == 0.0 => Number::Integer(value as i64),
        number => number,
    }
}

type Localizations = Option<HashMap<Locale, String>>;

fn filled(localizations: &Localizations) -> Localizations {
    localizations.clone().filter(|map| !map.is_empty())
}

fn sorted<T: Clone>(values: &[T], key: impl Fn(&T) -> u32) -> Vec<T> {
    let mut values = values.to_vec();
    values.sort_by_key(key);
    values
}
