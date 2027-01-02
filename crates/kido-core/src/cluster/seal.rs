use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use base64::Engine;
use base64::engine::general_purpose::STANDARD_NO_PAD;
use ring::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use ring::hmac;
use ring::rand::{SecureRandom, SystemRandom};

/// Length of the random part that gives every process a key of its own, and of the number behind it.
const SALT: usize = 16;
const COUNT: usize = 8;

/// Encrypts what goes through the hub with the bot's token. Whoever can read the hub would otherwise see what the
/// processes say to each other, and one who can write could forge a session, which makes the bot send its token to an
/// address of their choice.
#[derive(Clone)]
pub(crate) struct Seal(Arc<Inner>);

struct Inner {
    /// Makes the keys.
    main: hmac::Key,
    salt: [u8; SALT],
    /// The key of this process. `None` only if the cipher refused it, which cannot happen with 32 bytes.
    own: Option<LessSafeKey>,
    /// No number may be used twice with the same key.
    count: AtomicU64,
}

impl fmt::Debug for Seal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Seal(..)")
    }
}

fn key(main: &hmac::Key, salt: &[u8]) -> Option<LessSafeKey> {
    Some(LessSafeKey::new(UnboundKey::new(&AES_256_GCM, hmac::sign(main, salt).as_ref()).ok()?))
}

fn nonce(count: [u8; COUNT]) -> Nonce {
    let mut nonce = [0; 12];
    for (to, from) in nonce.iter_mut().zip(count) {
        *to = from;
    }
    Nonce::assume_unique_for_key(nonce)
}

impl Seal {
    pub fn new(token: &str) -> Self {
        let main = hmac::Key::new(hmac::HMAC_SHA256, format!("kido cluster 2\0{token}").as_bytes());
        let mut salt = [0; SALT];
        // Only has to be different from that of the others, so a weaker source will do.
        if SystemRandom::new().fill(&mut salt).is_err() {
            salt = fastrand::u128(..).to_be_bytes();
        }
        Self(Arc::new(Inner { own: key(&main, &salt), main, salt, count: AtomicU64::new(0) }))
    }

    /// `place` is where the text belongs, so that it cannot be used anywhere else.
    pub fn close(&self, place: &str, text: &str) -> String {
        let count = self.0.count.fetch_add(1, Ordering::Relaxed).to_be_bytes();
        let mut data = text.as_bytes().to_vec();
        let sealed =
            self.0.own.as_ref().and_then(|own| {
                own.seal_in_place_append_tag(nonce(count), Aad::from(place.as_bytes()), &mut data).ok()
            });
        // Nobody can read nothing.
        sealed.map(|()| STANDARD_NO_PAD.encode([&self.0.salt[..], &count, &data].concat())).unwrap_or_default()
    }

    /// The text, if it was closed with the same token for the same place.
    pub fn open(&self, place: &str, sealed: &str) -> Option<String> {
        let all = STANDARD_NO_PAD.decode(sealed).ok()?;
        let (salt, rest) = all.split_at_checked(SALT)?;
        let (count, data) = rest.split_at_checked(COUNT)?;
        let mut data = data.to_vec();
        let text = key(&self.0.main, salt)?
            .open_in_place(nonce(count.try_into().ok()?), Aad::from(place.as_bytes()), &mut data)
            .ok()?;
        String::from_utf8(text.to_vec()).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opens_only_what_belongs_there() {
        let seal = Seal::new("token");
        let sealed = seal.close("shard 1", "a b\0c");
        assert_eq!(seal.open("shard 1", &sealed).as_deref(), Some("a b\0c"));
        assert_eq!(Seal::new("token").open("shard 1", &sealed).as_deref(), Some("a b\0c"), "of another process");
        assert_eq!(seal.open("shard 2", &sealed), None);
        assert_eq!(Seal::new("other").open("shard 1", &sealed), None);
        for place in 0..sealed.len() {
            let mut changed = sealed.clone().into_bytes();
            changed[place] = if changed[place] == b'A' { b'B' } else { b'A' };
            assert_eq!(seal.open("shard 1", &String::from_utf8(changed).unwrap()), None, "{place}");
        }
        for text in ["", "a", "a b", &sealed[..20]] {
            assert_eq!(seal.open("shard 1", text), None);
        }
    }

    #[test]
    fn hides_the_text_and_never_repeats_itself() {
        let seal = Seal::new("token");
        let (one, two) = (seal.close("a", "secret"), seal.close("a", "secret"));
        assert_ne!(one, two);
        assert!(!STANDARD_NO_PAD.decode(one).unwrap().windows(6).any(|part| part == b"secret"));
    }
}
