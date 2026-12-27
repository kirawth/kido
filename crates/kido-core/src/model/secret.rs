use std::fmt;

use serde::{Deserialize, Serialize};

use super::Param;

/// A token or password. Debug output hides it, [`Secret::expose`] shows it.
///
/// Serializing writes the real value, because it has to be sent and stored somewhere.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Secret(Box<str>);

impl Secret {
    /// The secret itself. Never log it.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(..)")
    }
}

impl From<&str> for Secret {
    fn from(secret: &str) -> Self {
        Self(secret.into())
    }
}

impl From<String> for Secret {
    fn from(secret: String) -> Self {
        Self(secret.into())
    }
}

impl Param<Secret> for &str {
    fn param(self) -> Secret {
        self.into()
    }
}

impl Param<Secret> for String {
    fn param(self) -> Secret {
        self.into()
    }
}
