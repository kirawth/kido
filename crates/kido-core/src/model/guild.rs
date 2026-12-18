use serde::{Deserialize, Deserializer, Serialize, Serializer};

use super::{Channel, ChannelType};

/// A flag that Discord writes as `null` when set and leaves out when not.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Present(pub bool);

impl<'de> Deserialize<'de> for Present {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        serde::de::IgnoredAny::deserialize(deserializer).map(|_| Self(true))
    }
}

impl Serialize for Present {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_none()
    }
}

impl Present {
    pub(crate) fn is_unset(&self) -> bool {
        !self.0
    }
}

/// A message nonce. Discord sends it as text or as a number.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Nonce(pub Box<str>);

impl<'de> Deserialize<'de> for Nonce {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Raw {
            Text(Box<str>),
            Number(i64),
        }
        Ok(match Raw::deserialize(deserializer)? {
            Raw::Text(text) => Self(text),
            Raw::Number(number) => Self(number.to_string().into()),
        })
    }
}

impl ChannelType {
    /// Whether this is a public, private or announcement thread.
    pub const fn is_thread(self) -> bool {
        matches!(self, Self::AnnouncementThread | Self::PublicThread | Self::PrivateThread)
    }
}

impl Channel {
    /// Text that mentions the channel in a message.
    pub fn mention(&self) -> String {
        self.id.mention()
    }
}
