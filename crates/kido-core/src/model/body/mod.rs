//! Request bodies, built with chained setters.

mod generated;
mod message;
mod validate;

use std::collections::HashMap;

use super::*;

pub use generated::*;
pub use message::*;
pub use validate::ValidationError;
pub(crate) use validate::validate_modal;

body! {
    /// A new description for the application, with translations.
    pub struct ApplicationDescription {
        required {
            text = "default": String,
        }
        optional {
            localizations: HashMap<Locale, String>,
        }
        nullable {}
    }
}

body! {
    /// Body of [`UserHttp::create_lobby_message`](crate::http::UserHttp::create_lobby_message).
    pub struct CreateLobbyMessage {
        required {
            content: String,
        }
        optional {
            metadata: HashMap<String, String>,
            flags: MessageFlags,
        }
        nullable {}
    }
}
