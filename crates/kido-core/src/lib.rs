//! Everything that runs a Kido bot. Most people want the `kido` crate, which re-exports this one
//! together with the derive macros.
//!
//! - [`client`] puts a bot together and runs it.
//! - [`command`], [`component`] and [`modal`] define what users can do, [`context`] answers them.
//! - [`middleware`], [`collector`], [`cache`] and [`plugin`] build on these.
//! - [`cluster`] spreads a bot over several processes, and [`monitor`] shows how it is doing.
//! - [`oauth2`] logs users in, [`endpoint`] receives requests from Discord.
//! - [`text`] writes Discord's message markup.
//! - [`http`] and [`gateway`] talk to Discord, [`model`] has its types. None of the three knows about
//!   the framework above.

mod access;
pub mod app_event;
pub mod automod;
pub mod cache;
pub mod client;
pub mod clock;
pub mod cluster;
pub mod collector;
pub mod command;
pub mod component;
#[cfg(feature = "config")]
pub mod config;
pub mod context;
pub mod cooldown;
#[doc(hidden)]
pub mod custom_id;
pub mod denied;
pub mod dialog;
pub mod endpoint;
pub mod gateway;
pub mod handler;
pub mod http;
pub mod invites;
pub mod jobs;
pub mod languages;
pub mod lock;
pub mod middleware;
pub mod modal;
pub mod model;
pub mod monitor;
pub mod oauth2;
pub mod page;
pub mod plugin;
pub mod premium;
pub mod record;
mod reply;
pub mod schedule;
pub mod screen;
pub mod settings;
mod signature;
pub mod stash;
pub mod storage;
pub mod style;
pub mod switches;
pub mod template;
pub mod text;
#[cfg(feature = "voice")]
pub mod voice;
pub mod webhooks;

use std::pin::Pin;

pub use reply::Reply;

/// Any error. Handlers can use `?` on everything.
pub type Error = Box<dyn std::error::Error + Send + Sync>;
/// What handlers return.
pub type Result<T = (), E = Error> = std::result::Result<T, E>;

type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Tests the example of the README.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct Readme;
