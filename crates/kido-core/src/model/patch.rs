use serde::{Serialize, Serializer};

/// A field in an update request.
///
/// Leaving a field alone, clearing it and setting it are three different requests to Discord.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Patch<T> {
    /// Leave the current value.
    #[default]
    Keep,
    /// Clear the value.
    Null,
    /// Set a new value.
    Set(T),
}

impl<T> Patch<T> {
    /// Whether the field is left out of the request.
    pub const fn is_keep(&self) -> bool {
        matches!(self, Self::Keep)
    }
}

impl<T: Serialize> Serialize for Patch<T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Keep | Self::Null => serializer.serialize_none(),
            Self::Set(value) => value.serialize(serializer),
        }
    }
}
