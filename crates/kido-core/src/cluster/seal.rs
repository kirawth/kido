use std::fmt;

use base64::Engine;
use base64::engine::general_purpose::STANDARD_NO_PAD;
use ring::hmac;

/// Signs what goes through the hub. A forged session would make the bot send its token to an address of the
/// attacker's choice, and a forged message could be an order.
#[derive(Clone)]
pub(crate) struct Seal(hmac::Key);

impl fmt::Debug for Seal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Seal(..)")
    }
}

impl Seal {
    pub fn new(token: &str) -> Self {
        Self(hmac::Key::new(hmac::HMAC_SHA256, format!("kido cluster 1\0{token}").as_bytes()))
    }

    /// `place` is where the text belongs, so that it cannot be used anywhere else.
    fn signed(place: &str, text: &str) -> Vec<u8> {
        [place.as_bytes(), b"\0", text.as_bytes()].concat()
    }

    pub fn close(&self, place: &str, text: &str) -> String {
        let tag = hmac::sign(&self.0, &Self::signed(place, text));
        format!("{} {text}", STANDARD_NO_PAD.encode(tag))
    }

    /// The text, if it was closed with the same token for the same place.
    pub fn open<'a>(&self, place: &str, sealed: &'a str) -> Option<&'a str> {
        let (tag, text) = sealed.split_once(' ')?;
        let tag = STANDARD_NO_PAD.decode(tag).ok()?;
        hmac::verify(&self.0, &Self::signed(place, text), &tag).ok()?;
        Some(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opens_only_what_belongs_there() {
        let seal = Seal::new("token");
        let sealed = seal.close("shard 1", "a b\0c");
        assert_eq!(seal.open("shard 1", &sealed), Some("a b\0c"));
        assert_eq!(seal.open("shard 2", &sealed), None);
        assert_eq!(seal.open("shard 1", &sealed.replace("a b", "a c")), None);
        assert_eq!(Seal::new("other").open("shard 1", &sealed), None);
        assert_eq!(seal.open("shard 1", ""), None);
    }
}
