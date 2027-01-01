use std::collections::BTreeMap;

use super::ClientError;
use super::routes::Routes;
use crate::http::Http;
use crate::model::query::{ListApplicationCommandsQuery, ListGuildApplicationCommandsQuery};
use crate::model::*;

/// Tells Discord about the bot's commands. Uploads only where something changed.
pub(super) async fn register<S>(
    http: &Http,
    application: ApplicationId,
    routes: &Routes<S>,
    dev_guild: Option<GuildId>,
) -> Result<(), ClientError> {
    let failed = |source| ClientError::Http { doing: "register commands", source };
    let mut places: BTreeMap<Option<GuildId>, Vec<ApplicationCommand>> = BTreeMap::new();
    for route in routes.commands.values() {
        // Also without commands, because there may be old ones to delete.
        let commands = places.entry(route.guild.or(dev_guild)).or_default();
        if route.slash {
            commands.push(route.definition.clone());
        }
    }
    for (guild, mut commands) in places {
        commands.sort_by(|a, b| a.name.cmp(&b.name));
        let known = match guild {
            None => {
                http.list_application_commands(application)
                    .query(ListApplicationCommandsQuery::new().with_localizations(true))
                    .await
            }
            Some(guild) => {
                http.list_guild_application_commands(application, guild)
                    .query(ListGuildApplicationCommandsQuery::new().with_localizations(true))
                    .await
            }
        }
        .map_err(failed)?;
        let entry_point = |command: &&ApplicationCommand| command.kind == CommandType::PrimaryEntryPoint;
        if commands.iter().find(entry_point).is_none() {
            // Discord makes one for apps with an Activity. Leaving it out would delete it.
            commands.extend(known.iter().find(entry_point).cloned());
        }
        if same(&commands, &known) {
            tracing::debug!(?guild, "commands are up to date");
            continue;
        }
        match guild {
            None => http.set_application_commands(application, &commands).await,
            Some(guild) => http.set_guild_application_commands(application, guild, &commands).await,
        }
        .map_err(failed)?;
        tracing::info!(?guild, count = commands.len(), "registered commands");
    }
    Ok(())
}

fn same(ours: &[ApplicationCommand], known: &[ApplicationCommand]) -> bool {
    ours.len() == known.len()
        && ours.iter().all(|command| {
            let twin = known.iter().find(|known| known.kind == command.kind && known.name == command.name);
            twin.is_some_and(|twin| normal(command) == normal(twin))
        })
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

type Localizations = Option<std::collections::HashMap<Locale, String>>;

fn filled(localizations: &Localizations) -> Localizations {
    localizations.clone().filter(|map| !map.is_empty())
}

fn sorted<T: Clone>(values: &[T], key: impl Fn(&T) -> u32) -> Vec<T> {
    let mut values = values.to_vec();
    values.sort_by_key(key);
    values
}
