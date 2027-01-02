//! Discord's types: IDs, objects, events, components and request bodies.
//!
//! Nothing here does I/O. Enums keep values they do not know, flags keep unknown bits, and
//! unknown fields are ignored, so a change on Discord's side never breaks parsing.

#[macro_use]
mod macros;

pub mod body;
mod command;
pub mod component;
mod embed;
mod emoji;
pub mod event;
mod flags;
mod guild;
mod id;
mod image;
mod int;
mod interaction;
mod param;
mod parse;
mod patch;
mod permission;
pub mod presence;
pub mod query;
mod secret;
mod sku;
mod time;
mod types;
mod user;

use std::collections::HashMap;
use std::sync::Arc;

pub use body::{AllowedMentions, CreateMessage, EditMessage, ExecuteWebhook, File, ValidationError};
pub use command::*;
pub use component::AnyComponent;
pub use emoji::*;
pub use flags::*;
pub use guild::*;
pub use id::*;
pub use image::*;
pub use interaction::*;
pub use param::Param;
pub(crate) use parse::{parse, to_value};
pub use patch::Patch;
pub use secret::Secret;
pub use sku::*;
pub use time::*;
pub use types::*;
pub use user::MentionedUser;
