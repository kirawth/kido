//! Settings in a file, so that they can change without building the bot again.
//!
//! ```toml
//! [bot]
//! intents = ["guild_members"]
//! prefixes = ["!"]
//! dev_guild = "613425648685547541"
//! status = "idle"
//! activity = { type = "watching", name = "the door" }
//! ```
//!
//! ```no_run
//! use kido_core::client::Client;
//! use kido_core::config::Config;
//!
//! # async fn example() -> kido_core::Result {
//! let config = Config::load("kido.toml")?;
//! Client::builder(std::env::var("DISCORD_TOKEN")?).config(&config).run().await
//! # }
//! ```
//!
//! | Key in `[bot]` | Same as |
//! | --- | --- |
//! | `intents` | [`ClientBuilder::intents`], with names like `"guild_members"` |
//! | `prefixes` | [`ClientBuilder::prefix`] |
//! | `status`, `activity` | [`ClientBuilder::presence`] |
//! | `dev_guild` | [`ClientBuilder::dev_guild`] |
//! | `register_commands` | [`ClientBuilder::register_commands`] |
//! | `gateway` | [`ClientBuilder::gateway`] |
//! | `shards` | [`ClientBuilder::shards`] |
//! | `max_handlers` | [`ClientBuilder::max_handlers`] |
//!
//! Every key may be left out. The other tables of the file belong to plugins and to your own settings, which
//! [`Config::section`] reads.
//!
//! The token does not go in here. Keep it in an environment variable, because this file is meant to be
//! committed.

use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde::de::DeserializeOwned;
use toml::{Table, Value};

use crate::client::ClientBuilder;
use crate::handler::State;
use crate::model::presence::{Activity, Status, UpdatePresence};
use crate::model::{GuildId, Intents};

/// A settings file cannot be used.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ConfigError {
    /// The file cannot be read.
    #[error("could not read {}", path.display())]
    Read {
        /// The file.
        path: PathBuf,
        /// What went wrong.
        #[source]
        source: std::io::Error,
    },
    /// The file is not valid TOML.
    #[error("{}, line {line}: {message}", path.display())]
    Syntax {
        /// The file.
        path: PathBuf,
        /// The line with the mistake.
        line: usize,
        /// What is wrong with it.
        message: String,
    },
    /// A setting is wrong or unknown.
    #[error("{}, [{section}]: {message}", path.display())]
    Setting {
        /// The file.
        path: PathBuf,
        /// The table with the setting.
        section: String,
        /// What is wrong with it.
        message: String,
    },
}

/// A settings file.
#[derive(Clone)]
pub struct Config {
    path: PathBuf,
    tables: Table,
}

// Somebody may keep a secret in there after all.
impl std::fmt::Debug for Config {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Config").field("path", &self.path).finish_non_exhaustive()
    }
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct Bot {
    intents: Vec<String>,
    prefixes: Vec<String>,
    status: Option<StatusName>,
    activity: Option<ActivitySetting>,
    dev_guild: Option<GuildId>,
    register_commands: Option<bool>,
    gateway: Option<bool>,
    shards: Option<u32>,
    max_handlers: Option<usize>,
}

/// Unlike [`Status`], this refuses unknown names.
#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum StatusName {
    Online,
    Idle,
    Dnd,
    Invisible,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
enum ActivitySetting {
    Playing { name: String },
    Listening { name: String },
    Watching { name: String },
    Competing { name: String },
    Streaming { name: String, url: String },
    Custom { name: String },
}

impl From<ActivitySetting> for Activity {
    fn from(setting: ActivitySetting) -> Self {
        match setting {
            ActivitySetting::Playing { name } => Self::playing(name),
            ActivitySetting::Listening { name } => Self::listening(name),
            ActivitySetting::Watching { name } => Self::watching(name),
            ActivitySetting::Competing { name } => Self::competing(name),
            ActivitySetting::Streaming { name, url } => Self::streaming(name, url),
            ActivitySetting::Custom { name } => Self::custom(name),
        }
    }
}

impl Config {
    /// Reads a file.
    pub fn load(path: impl AsRef<Path>) -> Result<Self, ConfigError> {
        let path = path.as_ref().to_owned();
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(source) => return Err(ConfigError::Read { path, source }),
        };
        match text.parse() {
            Ok(tables) => Ok(Self { path, tables }),
            // The error itself would show the line, whatever is in it.
            Err(error) => Err(ConfigError::Syntax {
                path,
                line: error.span().and_then(|span| text.get(..span.start)).unwrap_or_default().matches('\n').count()
                    + 1,
                message: toml::de::Error::message(&error).to_owned(),
            }),
        }
    }

    /// Reads a table as your own type. A table that is not there counts as an empty one.
    ///
    /// Put `#[serde(deny_unknown_fields)]` on the type, so that a misspelled setting is an error and not
    /// ignored.
    pub fn section<T: DeserializeOwned>(&self, name: &str) -> Result<T, ConfigError> {
        let table = self.tables.get(name).cloned().unwrap_or_else(|| Value::Table(Table::new()));
        table.try_into().map_err(|error: toml::de::Error| self.wrong(name, error.message()))
    }

    fn wrong(&self, section: &str, message: impl Into<String>) -> ConfigError {
        ConfigError::Setting { path: self.path.clone(), section: section.to_owned(), message: message.into() }
    }

    fn bot(&self) -> Result<(Intents, Bot), ConfigError> {
        let wrong = |message: &str| Err(self.wrong("bot", message));
        let Some(table) = self.tables.get("bot") else { return wrong("there is no such table") };
        if table.get("token").is_some() {
            return wrong(
                "the token belongs in an environment variable, so remove it here, and reset it if others could see \
                 this file",
            );
        }
        let settings: Bot = self.section("bot")?;
        let mut intents = Intents::empty();
        for name in &settings.intents {
            let Some(intent) = Intents::from_name(&name.to_ascii_uppercase()) else {
                return wrong(&format!("there is no intent `{name}`"));
            };
            intents |= intent;
        }
        Ok((intents, settings))
    }
}

impl Bot {
    fn apply<S: State>(self, mut bot: ClientBuilder<S>) -> ClientBuilder<S> {
        for prefix in self.prefixes {
            bot = bot.prefix(prefix);
        }
        if self.status.is_some() || self.activity.is_some() {
            let status = match self.status {
                None | Some(StatusName::Online) => Status::Online,
                Some(StatusName::Idle) => Status::Idle,
                Some(StatusName::Dnd) => Status::DoNotDisturb,
                Some(StatusName::Invisible) => Status::Invisible,
            };
            let activities = self.activity.map(Activity::from).into_iter().collect();
            bot = bot.presence(UpdatePresence { activities, ..Default::default() }.status(status));
        }
        if let Some(guild) = self.dev_guild {
            bot = bot.dev_guild(guild);
        }
        if let Some(register) = self.register_commands {
            bot = bot.register_commands(register);
        }
        if let Some(connect) = self.gateway {
            bot = bot.gateway(connect);
        }
        if let Some(shards) = self.shards {
            bot = bot.shards(shards);
        }
        if let Some(handlers) = self.max_handlers {
            bot = bot.max_handlers(handlers);
        }
        bot
    }
}

impl<S: State> ClientBuilder<S> {
    /// Takes the settings from the table `[bot]` of a file. See [`config`](crate::config).
    ///
    /// Intents and prefixes are added to those from the code. Everything else counts as if it was set here,
    /// so what comes later wins. The bot does not start if a setting is wrong.
    pub fn config(self, config: &Config) -> Self {
        match config.bot() {
            Ok((intents, settings)) => settings.apply(self.intents(intents)),
            Err(error) => self.problem(error.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(text: &str) -> Config {
        Config { path: "kido.toml".into(), tables: text.parse().unwrap() }
    }

    fn error(text: &str) -> String {
        config(text).bot().map(drop).unwrap_err().to_string()
    }

    #[test]
    fn mistakes_say_where_they_are() {
        assert_eq!(error(""), "kido.toml, [bot]: there is no such table");
        assert_eq!(
            error("[bot]\nintents = [\"guilds\", \"messages\"]"),
            "kido.toml, [bot]: there is no intent `messages`"
        );
        assert!(error("[bot]\nprefix = \"!\"").contains("unknown field `prefix`"));
        assert!(error("[bot]\nstatus = \"away\"").contains("away"));
        assert!(error("[bot]\ndev_guild = \"abc\"").starts_with("kido.toml, [bot]: "));
        let token = error("[bot]\ntoken = \"hunter2\"");
        assert!(token.contains("environment variable") && !token.contains("hunter2"), "{token}");
    }

    #[test]
    fn a_syntax_error_has_a_line_but_not_its_text() {
        let path = std::env::temp_dir().join(format!("kido-config-{}.toml", std::process::id()));
        std::fs::write(&path, "[bot]\nshards = 2\ntoken = hunter2\n").unwrap();
        let error = Config::load(&path).unwrap_err().to_string();
        std::fs::remove_file(&path).unwrap();
        assert!(error.contains(", line 3: ") && !error.contains("hunter2"), "{error}");
        assert!(matches!(Config::load(&path), Err(ConfigError::Read { .. })));
    }

    #[test]
    fn sections_belong_to_whoever_reads_them() {
        #[derive(Debug, Default, PartialEq, Deserialize)]
        #[serde(default, deny_unknown_fields)]
        struct Tickets {
            limit: u32,
        }
        let config = config("[tickets]\nlimit = 3\n[typo]\nlimt = 3");
        assert_eq!(config.section::<Tickets>("tickets").unwrap(), Tickets { limit: 3 });
        assert_eq!(config.section::<Tickets>("none").unwrap(), Tickets::default());
        assert!(config.section::<Tickets>("typo").unwrap_err().to_string().contains("limt"));
    }
}
