use std::path::PathBuf;

use kido::model::{GuildId, UserId};
use serde::Deserialize;

/// What the table `[gyo]` of a settings file may hold.
#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct File {
    pub owners: Vec<UserId>,
    pub application_owners: Option<bool>,
    pub team_members: Option<bool>,
    pub warn_others: Option<bool>,
    pub prefixes: Vec<String>,
    pub slash_command: Option<SlashCommand>,
    pub folder: Option<PathBuf>,
}

#[derive(Deserialize)]
#[serde(untagged)]
pub(crate) enum SlashCommand {
    Everywhere(bool),
    Guild(GuildId),
}
