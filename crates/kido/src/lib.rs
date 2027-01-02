//! A framework for Discord bots.
//!
//! ```no_run
//! use kido::prelude::*;
//!
//! /// Say hello
//! #[derive(Command)]
//! struct Hello {
//!     /// Who to greet
//!     user: Option<User>,
//! }
//!
//! impl<S: State> Run<S> for Hello {
//!     async fn run(self, ctx: Context<S>) -> kido::Result {
//!         let user = self.user.as_ref().unwrap_or(ctx.user());
//!         ctx.reply(format!("Hello, {}!", user.mention())).await?;
//!         Ok(())
//!     }
//! }
//!
//! #[tokio::main]
//! async fn main() -> kido::Result {
//!     Client::builder(std::env::var("DISCORD_TOKEN")?).command::<Hello>().run().await
//! }
//! ```
//!
//! # Where to look
//!
//! - [`Client::builder`] puts a bot together.
//! - [`macro@Command`], [`macro@Choice`], [`macro@Component`] and [`macro@Modal`] define what users can do.
//! - [`Context`] answers them.
//! - [`middleware`] runs checks first and passes data to handlers.
//! - [`ClientBuilder::event`](client::ClientBuilder::event) handles gateway events from
//!   [`model::event`].
//! - [`app_event`] has events that Discord does not send by itself, and yours.
//! - [`style`] is one look for the whole bot, and [`template`] is for messages that admins write themselves.
//! - [`screen`] is for messages that remember a value and change with it, such as menus, games and dashboards.
//! - [`schedule`] runs something later or every day, [`jobs`] goes through long lists in the background, and
//!   [`settings`] belong to each server. The [`storage`] remembers all of it.
//! - [`languages!`] makes methods from files with texts in several languages.
//! - [`premium`] is for what users buy.
//! - [`automod`] finds spam, links and raids, [`webhooks`] speaks with other names, and [`page`] saves a channel
//!   as a web page.
//! - [`lock`] is for what only one process may do.
//! - [`help`] is a ready command that explains the others.
//! - [`cache`] keeps what Discord sends, only as much as you choose.
//! - [`cluster`] spreads a bot over several processes.
//! - [`monitor`] shows how a running bot is doing: health checks, Prometheus, a page, and reports of errors.
//! - [`collector`] waits for clicks, forms and messages inside a handler.
//! - [`endpoint`] receives interactions and webhook events over HTTP instead of the gateway.
//! - [`oauth2`] lets users log in with Discord.
//! - `kido::voice` joins voice channels, with the feature `voice`.
//! - [`text`] writes bold text, lists, links and so on, and escapes what users typed.
//! - [`http`] has a method for every REST operation, and
//!   [`Client::api`] reaches routes that this version does not know.
//!
//! The guides are at [kido.h4sib.pro](https://kido.h4sib.pro/docs).
//!
//! # Features
//!
//! | Feature | Default | Meaning |
//! |---|---|---|
//! | `zlib` | yes | Gateway compression in pure Rust |
//! | `zstd` | no | Gateway compression through the C library, which needs a C compiler |
//! | `config` | no | Settings in a TOML file, in `kido::config` |
//! | `redis` | no | A cache in Redis, in `kido::redis` |
//! | `redis-tls` | no | The same with encrypted connections |
//! | `voice` | no | Voice channels, in `kido::voice`. Needs Rust 1.94 |
//!
//! # Stability
//!
//! Discord adds fields and values all the time, so its types are `#[non_exhaustive]` and unknown
//! values are kept. New ones arrive in minor releases.

#![forbid(unsafe_code)]

// The derives write `::kido`, also in here.
extern crate self as kido;

pub mod help;

#[cfg(feature = "config")]
#[doc(inline)]
pub use kido_core::config;
#[cfg(feature = "voice")]
#[doc(inline)]
pub use kido_core::voice;
#[doc(inline)]
pub use kido_core::{
    Error, Reply, Result, app_event, automod, cache, client, clock, cluster, collector, command, component, context,
    cooldown, denied, dialog, endpoint, gateway, handler, http, invites, jobs, languages, lock, middleware, modal,
    model, monitor, oauth2, page, plugin, premium, record, schedule, screen, settings, stash, storage, style, switches,
    template, text, webhooks,
};
pub use kido_core::{client::Client, context::Context};
pub use kido_macros::{Choice, Command, Component, Modal, TextOption, command_fn, event_fn, languages, load};
#[cfg(feature = "redis")]
#[doc(inline)]
pub use kido_redis as redis;

/// What most bots need. Bring it into scope with `use kido::prelude::*`.
pub mod prelude {
    pub use kido_core::client::Client;
    pub use kido_core::command::{Autocomplete, Choice, Command, Mentionable};
    pub use kido_core::component::Component;
    pub use kido_core::context::{AutocompleteContext, BaseContext, ComponentContext, Context, ModalContext};
    pub use kido_core::cooldown::{Cooldown, CooldownBy, CooldownRule};
    pub use kido_core::denied::Denied;
    pub use kido_core::handler::{Run, State};
    pub use kido_core::middleware::{
        Alone, AloneInGuild, Any, Flow, GuildOnly, HasRole, InChannel, Middleware, Not, OwnerOnly, RequirePermissions,
    };
    pub use kido_core::modal::Modal;
    pub use kido_core::model::component::*;
    pub use kido_core::model::event::*;
    pub use kido_core::model::*;
    pub use kido_macros::{Choice, Command, Component, Modal, TextOption, command_fn, event_fn};
}

/// Adds several commands at once.
///
/// ```
/// # use kido::prelude::*;
/// # #[command_fn(description = "a")] async fn ban<S: State>(_: Context<S>) -> kido::Result { Ok(()) }
/// # #[command_fn(description = "b")] async fn kick<S: State>(_: Context<S>) -> kido::Result { Ok(()) }
/// # #[derive(Component)] #[component("undo")] struct Undo;
/// # impl<S: State> Run<S> for Undo { async fn run(self, _: ComponentContext<S>) -> kido::Result { Ok(()) } }
/// # let bot = Client::builder("token");
/// bot.plugin(kido::commands![ban, kick]).plugin(kido::components![Undo])
/// # ;
/// ```
#[macro_export]
macro_rules! commands {
    ($($command:ty),* $(,)?) => { $crate::__private::from_fn(|bot| bot$(.command::<$command>())*) };
}

/// Adds several components at once. See [`commands!`].
#[macro_export]
macro_rules! components {
    ($($component:ty),* $(,)?) => { $crate::__private::from_fn(|bot| bot$(.component::<$component>())*) };
}

/// Adds several modals at once. See [`commands!`].
#[macro_export]
macro_rules! modals {
    ($($modal:ty),* $(,)?) => { $crate::__private::from_fn(|bot| bot$(.modal::<$modal>())*) };
}

/// What the derives need. Not part of the public API.
#[doc(hidden)]
pub mod __private {
    use std::collections::HashMap;

    pub use kido_core::client::{guard, run_subcommand};
    use kido_core::command::{Command, OptionValue};
    pub use kido_core::custom_id::{Captures, Escaped, to_sign};
    pub use kido_core::modal::{build_choice, read_choice};
    use kido_core::model::{CommandChoice, CommandOption, CommandOptionType, Locale};
    pub use kido_core::plugin::from_fn;
    pub use serde_json::Value;

    type Localized = Option<HashMap<Locale, String>>;

    pub fn localized(texts: &[(&str, &str)]) -> Localized {
        (!texts.is_empty()).then(|| texts.iter().map(|&(locale, text)| (locale.into(), text.to_owned())).collect())
    }

    pub fn choice(name: &str, value: &str, names: Localized) -> CommandChoice {
        let mut choice = CommandChoice::new(name, value);
        choice.name_localizations = names;
        choice
    }

    pub fn option<T: OptionValue>(
        name: &str,
        description: &str,
        names: Localized,
        descriptions: Localized,
    ) -> CommandOption {
        let mut option = CommandOption::default();
        option.kind = T::KIND;
        option.name = name.to_owned();
        option.description = description.to_owned();
        option.required = T::REQUIRED;
        option.name_localizations = names;
        option.description_localizations = descriptions;
        T::describe(&mut option);
        option
    }

    /// Whether no name is there twice.
    #[allow(clippy::indexing_slicing, reason = "the loops stay in bounds, and it only runs in the compiler")]
    pub const fn all_different(names: &[&str]) -> bool {
        const fn same(a: &[u8], b: &[u8]) -> bool {
            let mut index = 0;
            while index < a.len() && index < b.len() && a[index] == b[index] {
                index += 1;
            }
            index == a.len() && index == b.len()
        }
        let mut first = 0;
        while first < names.len() {
            let mut second = first + 1;
            while second < names.len() {
                if same(names[first].as_bytes(), names[second].as_bytes()) {
                    return false;
                }
                second += 1;
            }
            first += 1;
        }
        true
    }

    /// Discord wants required options first. Within the two groups, the order of the fields stays.
    pub fn required_first(mut options: Vec<CommandOption>) -> Vec<CommandOption> {
        options.sort_by_key(|option| !option.required);
        options
    }

    pub fn subcommand<C: Command>() -> CommandOption {
        let command = C::definition();
        let mut option = CommandOption::default();
        option.kind = if C::DEPTH == 0 { CommandOptionType::SubCommand } else { CommandOptionType::SubCommandGroup };
        option.name = command.name;
        option.name_localizations = command.name_localizations;
        option.description = command.description;
        option.description_localizations = command.description_localizations;
        option.options = command.options;
        option
    }
}

/// Tests the example of the README.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct Readme;

/// A button that only one user can use does not compile without that user. This is found when the program is
/// built, not by `cargo check`, so it is tested here.
///
/// ```
/// # use kido::prelude::*;
/// # #[derive(Component)] #[component("close", owner_only)] struct Close;
/// # impl<S: State> Run<S> for Close { async fn run(self, _: ComponentContext<S>) -> kido::Result { Ok(()) } }
/// fn button(ctx: &ComponentContext<()>) -> Button { ctx.sign(Close).button("Close") }
/// ```
///
/// ```compile_fail,E0080
/// # use kido::prelude::*;
/// # #[derive(Component)] #[component("close", owner_only)] struct Close;
/// # impl<S: State> Run<S> for Close { async fn run(self, _: ComponentContext<S>) -> kido::Result { Ok(()) } }
/// fn main() { Close.button("Close"); }
/// ```
#[cfg(doctest)]
struct Unsigned;
