use std::fmt;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
#[cfg(any(feature = "eval", feature = "shell"))]
use std::time::Duration;

use kido::client::ClientBuilder;
use kido::handler::State;
use kido::model::{GuildId, Intents, UserId};
use kido::plugin::Plugin;

use crate::audit::AuditEntry;
use crate::console::{AuditHook, Console, Rule};
use crate::handlers::Open;
use crate::mode::{Mode, Modes, RedisAdapter, SqlAdapter};
use crate::modes;
use crate::parse;
use crate::redact::{self, Redactor};
use crate::remote;
use crate::session::Sessions;
#[cfg(feature = "config")]
use crate::settings::SlashCommand;
use crate::view::{CodeForm, Control, EditForm, PageForm, SendForm};

/// The console, ready to be added to a bot with [`ClientBuilder::plugin`].
#[must_use = "add it to a bot with `ClientBuilder::plugin`"]
pub struct Gyo<S = ()>(GyoBuilder<S>);

/// Settings for the console, from [`Gyo::builder`].
#[must_use = "call `build` and add the result to a bot"]
pub struct GyoBuilder<S = ()> {
    owners: Vec<UserId>,
    /// Settings that cannot be read.
    problems: Vec<String>,
    application_owners: bool,
    team_members: bool,
    warn_others: bool,
    prefixes: Vec<String>,
    secrets: Vec<String>,
    modes: Vec<Mode<S>>,
    rules: Vec<Rule>,
    audit: Option<AuditHook>,
    slash: Option<Option<GuildId>>,
    folder: PathBuf,
    adapters: modes::data::Adapters,
    #[cfg(feature = "eval")]
    eval: modes::eval::Settings,
    #[cfg(feature = "shell")]
    shell: modes::shell::Settings,
}

impl<S> fmt::Debug for Gyo<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Gyo").field(&self.0).finish()
    }
}

impl<S> fmt::Debug for GyoBuilder<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Secrets stay out of this.
        f.debug_struct("GyoBuilder").field("owners", &self.owners).finish_non_exhaustive()
    }
}

impl<S: State> Gyo<S> {
    /// Starts with the default settings: whoever owns the application is an owner, and the console
    /// answers to the prefixes of the bot and to mentions.
    pub fn builder() -> GyoBuilder<S> {
        GyoBuilder {
            owners: Vec::new(),
            problems: Vec::new(),
            application_owners: true,
            team_members: true,
            warn_others: true,
            prefixes: Vec::new(),
            secrets: Vec::new(),
            modes: Vec::new(),
            rules: Vec::new(),
            audit: None,
            slash: None,
            folder: PathBuf::from("."),
            adapters: modes::data::Adapters::default(),
            #[cfg(feature = "eval")]
            eval: modes::eval::Settings::default(),
            #[cfg(feature = "shell")]
            shell: modes::shell::Settings::default(),
        }
    }
}

impl<S: State> GyoBuilder<S> {
    /// Lets a user in, besides those who own the application. Call it once per user.
    pub fn owner(mut self, user: impl Into<UserId>) -> Self {
        self.owners.push(user.into());
        self
    }

    /// Lets in the users whose IDs are in an environment variable, such as `OWNER_IDS=123,456`. Brackets
    /// and quotes around the IDs are fine. Without the variable, or if it is empty, nobody is added.
    ///
    /// The bot does not start if there is anything but IDs in the variable.
    ///
    /// ```
    /// let gyo: gyo::Gyo = gyo::Gyo::builder().owners_from_env("OWNER_IDS").build();
    /// ```
    pub fn owners_from_env(mut self, variable: &str) -> Self {
        let Some(ids) = std::env::var_os(variable) else { return self };
        match ids.to_str().and_then(parse::ids) {
            Some(ids) => self.owners.extend(ids),
            // What is in it stays out of the message, because it could be a secret in the wrong place.
            None => self.problems.push(format!("`{variable}` needs the IDs of gyo's owners, separated by commas")),
        }
        self
    }

    /// Takes settings from the table `[gyo]` of a file. The bot does not start if one is wrong.
    ///
    /// ```toml
    /// [gyo]
    /// owners = ["80351110224678912"]
    /// application_owners = true
    /// team_members = false
    /// warn_others = false
    /// prefixes = ["?"]
    /// slash_command = true           # or the ID of a guild
    /// folder = "/srv/bot"
    /// ```
    ///
    /// Each key does the same as the method of `GyoBuilder` with that name, and may be left out. Owners and
    /// prefixes are added to the others. Whoever can change the file can make themselves an owner.
    #[cfg(feature = "config")]
    pub fn config(mut self, config: &kido::config::Config) -> Self {
        let file: crate::settings::File = match config.section("gyo") {
            Ok(file) => file,
            Err(error) => {
                self.problems.push(error.to_string());
                return self;
            }
        };
        self.owners.extend(file.owners);
        self.prefixes.extend(file.prefixes);
        self.application_owners = file.application_owners.unwrap_or(self.application_owners);
        self.team_members = file.team_members.unwrap_or(self.team_members);
        self.warn_others = file.warn_others.unwrap_or(self.warn_others);
        self.folder = file.folder.unwrap_or(self.folder);
        match file.slash_command {
            None => {}
            Some(SlashCommand::Everywhere(on)) => self.slash = on.then_some(None),
            Some(SlashCommand::Guild(guild)) => self.slash = Some(Some(guild)),
        }
        self
    }

    /// Whether the owner of the application, or of its team, is let in. They are by default.
    ///
    /// Without them, the members of the team stay out as well.
    pub fn application_owners(mut self, allowed: bool) -> Self {
        self.application_owners = allowed;
        self
    }

    /// Whether the members of the application's team with the role Admin or Developer are let in, besides
    /// its owner. They are by default.
    pub fn team_members(mut self, allowed: bool) -> Self {
        self.team_members = allowed;
        self
    }

    /// Whether those who are not let in are told so. They are by default. With `false` they get no answer,
    /// and cannot tell from a message that the bot has a console.
    ///
    /// A message is answered at most once in 30 seconds for each user, so that nobody can make the bot
    /// flood a channel. Only the user sees the answer to a button, a form or `/gyo`.
    pub fn warn_others(mut self, warn: bool) -> Self {
        self.warn_others = warn;
        self
    }

    /// Adds a prefix for the console alone, so that `?` makes it answer to `?gyo` and `?g`. The bot's own
    /// prefixes work without this.
    ///
    /// This requests the message content intent, which has to be switched on in the Developer Portal.
    pub fn prefix(mut self, prefix: impl Into<String>) -> Self {
        self.prefixes.push(prefix.into());
        self
    }

    /// Adds the command `/gyo`, which opens a form for code. Discord shows it to administrators, but it
    /// only answers owners.
    pub fn slash_command(mut self) -> Self {
        self.slash = Some(None);
        self
    }

    /// Adds the command `/gyo` in one guild only.
    pub fn guild_slash_command(mut self, guild: impl Into<GuildId>) -> Self {
        self.slash = Some(Some(guild.into()));
        self
    }

    /// Hides a value from everything the console shows, in every form it is likely to take. Values with
    /// fewer than 6 characters are ignored, because they would match ordinary text.
    ///
    /// The bot's token and environment variables whose name sounds like a secret are always hidden.
    pub fn secret(mut self, secret: impl Into<String>) -> Self {
        self.secrets.push(secret.into());
        self
    }

    /// Adds a mode. It replaces a built-in one with the same name.
    pub fn mode(mut self, mode: Mode<S>) -> Self {
        self.modes.push(mode);
        self
    }

    /// Asks before input runs for which `applies` returns true. It gets the name of the mode and the
    /// input. The reason ends the sentence "This input …".
    ///
    /// ```
    /// let gyo: gyo::Gyo = gyo::Gyo::builder()
    ///     .confirm("deploys the bot", |mode, input| mode == "sh" && input.contains("deploy"))
    ///     .build();
    /// ```
    pub fn confirm(
        mut self,
        reason: &'static str,
        applies: impl Fn(&str, &str) -> bool + Send + Sync + 'static,
    ) -> Self {
        self.rules.push((reason, Box::new(applies)));
        self
    }

    /// Calls a function for everything done with the console, and for everyone who was refused.
    pub fn audit(mut self, hook: impl Fn(&AuditEntry) + Send + Sync + 'static) -> Self {
        self.audit = Some(Box::new(hook));
        self
    }

    /// Sets the folder where paths and commands start, by default the one the bot runs in.
    pub fn folder(mut self, folder: impl Into<PathBuf>) -> Self {
        self.folder = folder.into();
        self
    }

    /// Runs the queries of the `sql` mode.
    pub fn sql(mut self, adapter: impl SqlAdapter) -> Self {
        self.adapters.set_sql(adapter);
        self
    }

    /// Runs the commands of the `redis` mode.
    pub fn redis(mut self, adapter: impl RedisAdapter) -> Self {
        self.adapters.set_redis(adapter);
        self
    }

    /// Adds a constant to the scripts of the `eval` mode.
    ///
    /// ```
    /// let gyo: gyo::Gyo = gyo::Gyo::builder().constant("answer", 42_i64).build();
    /// ```
    #[cfg(feature = "eval")]
    pub fn constant(mut self, name: impl Into<String>, value: impl Into<rhai::Dynamic>) -> Self {
        self.eval.constants.push((name.into(), value.into()));
        self
    }

    /// Adds functions and types to the scripts of the `eval` mode.
    ///
    /// Scripts run on a thread of their own. To wait for something async in a function, use
    /// `tokio::runtime::Handle::current().block_on(..)`.
    ///
    /// ```
    /// let gyo: gyo::Gyo = gyo::Gyo::builder()
    ///     .engine(|engine| {
    ///         engine.register_fn("double", |number: i64| number * 2);
    ///     })
    ///     .build();
    /// ```
    #[cfg(feature = "eval")]
    pub fn engine(mut self, setup: impl Fn(&mut rhai::Engine) + Send + Sync + 'static) -> Self {
        self.eval.setup.push(Box::new(setup));
        self
    }

    /// Sets how long a script may run, 30 seconds by default.
    #[cfg(feature = "eval")]
    pub fn eval_timeout(mut self, time: Duration) -> Self {
        self.eval.timeout = time;
        self
    }

    /// Sets the program that runs commands, by default PowerShell on Windows and `$SHELL` elsewhere.
    #[cfg(feature = "shell")]
    pub fn shell(mut self, program: impl Into<String>) -> Self {
        self.shell.program = program.into();
        self
    }

    /// Sets how long a command may run, 5 minutes by default.
    #[cfg(feature = "shell")]
    pub fn shell_timeout(mut self, time: Duration) -> Self {
        self.shell.timeout = time;
        self
    }

    /// Finishes the settings.
    pub fn build(self) -> Gyo<S> {
        Gyo(self)
    }
}

impl<S: State> Plugin<S> for Gyo<S> {
    fn install(self, mut bot: ClientBuilder<S>) -> ClientBuilder<S> {
        let Self(settings) = self;
        let watch = Arc::new(modes::watch::Watch::default());
        let folder: Arc<std::path::Path> = settings.folder.into();
        let mut modes = modes::system::modes();
        modes.extend(modes::data::modes(settings.adapters));
        modes.extend(modes::files::modes(folder.clone()));
        modes.push(modes::net::mode());
        modes.extend(modes::watch::modes(&watch));
        #[cfg(feature = "eval")]
        modes.extend(modes::eval::modes(settings.eval));
        #[cfg(feature = "shell")]
        modes.extend(modes::shell::modes(settings.shell, folder));
        #[cfg(feature = "voice")]
        modes.push(modes::voice::mode());
        for mode in &settings.modes {
            if !mode.has_valid_names() {
                bot = bot.problem(format!(
                    "the names of the gyo mode `{}` need 1 to 32 lower-case letters, digits, `-`, `_` or `.`",
                    mode.name
                ));
            }
        }
        modes.extend(settings.modes);
        bot = settings.problems.into_iter().fold(bot, ClientBuilder::problem);

        if !settings.prefixes.is_empty() {
            bot = bot.intents(Intents::MESSAGE_CONTENT);
        }
        let token = bot.token().trim_start_matches("Bot ").to_owned();
        let secrets = settings.secrets.into_iter().chain([token]).chain(redact::from_env());
        let console = Arc::new(Console {
            modes: Modes::new(modes),
            redactor: Redactor::new(secrets),
            sessions: Sessions::default(),
            owners: settings.owners,
            application_owners: settings.application_owners.then(Mutex::default),
            team_members: settings.team_members,
            warnings: settings.warn_others.then(Mutex::default),
            prefixes: settings.prefixes,
            rules: settings.rules,
            audit: settings.audit,
            triggers: OnceLock::new(),
            sweeper: OnceLock::new(),
            remote_runs: Mutex::default(),
        });

        bot = match settings.slash {
            None => bot,
            Some(None) => bot.command::<Open>().modal::<CodeForm>(),
            Some(Some(guild)) => bot.guild_command::<Open>(guild).modal::<CodeForm>(),
        };
        let (starting, messages, edits, deletions, asked) =
            (console.clone(), console.clone(), console.clone(), console.clone(), console.clone());
        let (requests, middleware) = (watch.clone(), watch.clone());
        bot.extension(console)
            .component::<Control>()
            .modal::<PageForm>()
            .modal::<EditForm>()
            .modal::<SendForm>()
            .event(move |client, message| {
                let console = messages.clone();
                async move {
                    console.on_message(client, message).await;
                    Ok(())
                }
            })
            .event(move |client, message| {
                let console = edits.clone();
                async move {
                    console.on_edit(client, message).await;
                    Ok(())
                }
            })
            .event(move |client, message| {
                let console = deletions.clone();
                async move {
                    console.on_delete(client, message).await;
                    Ok(())
                }
            })
            .on_ask(remote::TOPIC, move |client, question| {
                let console = asked.clone();
                async move { remote::answer(console, client, question).await }
            })
            .observe_events(move |event| watch.event(event))
            .observe_requests(move |request| requests.request(request))
            .observe_middleware(move |info| middleware.middleware(info))
            .on_start(move |client| async move {
                starting.start(&client);
                Ok(())
            })
    }
}
