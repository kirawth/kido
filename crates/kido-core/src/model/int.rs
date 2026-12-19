use std::fmt;
use std::marker::PhantomData;
use std::str::FromStr;

use serde::de::{Error, Visitor};
use serde::{Deserialize, Deserializer};

/// Reads an integer written as a number or as a string.
pub(crate) fn deserialize<'de, D: Deserializer<'de>, T: TryFrom<u64> + FromStr>(
    deserializer: D,
) -> Result<T, D::Error> {
    struct Integer<T>(PhantomData<T>);

    impl<T: TryFrom<u64> + FromStr> Visitor<'_> for Integer<T> {
        type Value = T;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("an unsigned integer, or one in a string")
        }

        fn visit_u64<E: Error>(self, value: u64) -> Result<T, E> {
            T::try_from(value).map_err(|_| E::custom("integer out of range"))
        }

        fn visit_i64<E: Error>(self, value: i64) -> Result<T, E> {
            u64::try_from(value).map_err(|_| E::custom("negative integer")).and_then(|value| self.visit_u64(value))
        }

        fn visit_str<E: Error>(self, value: &str) -> Result<T, E> {
            value.parse().map_err(|_| E::custom("not an integer"))
        }
    }

    deserializer.deserialize_any(Integer(PhantomData))
}

/// Reads `null` as the default value.
pub(crate) fn or_default<'de, D: Deserializer<'de>, T: Deserialize<'de> + Default>(
    deserializer: D,
) -> Result<T, D::Error> {
    Option::deserialize(deserializer).map(Option::unwrap_or_default)
}
