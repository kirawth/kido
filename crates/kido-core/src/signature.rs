//! Custom IDs that only the bot can make.
//!
//! A signature follows the custom ID after `%~`. That cannot be a part of a value, in which `%` is escaped.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use ring::hmac;

use crate::model::UserId;

const MARK: &str = "%~";
/// Enough that nobody can guess it, and short because a custom ID has only 100 characters.
const TAG: usize = 12;
const OWNER: usize = 8;

/// Whether a component or form is signed, and for whom.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sign {
    /// Anybody could make up its custom ID.
    No,
    /// Only the bot can make it.
    Value,
    /// Only the bot can make it, and only one user can use it.
    Owner,
}

/// What a signature says.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Verdict {
    /// There is none, or it is right.
    Fine,
    /// The bot did not make this.
    Forged,
    /// It is for somebody else.
    NotYours,
}

/// The key that signs custom IDs.
pub(crate) struct Signer(hmac::Key);

impl Signer {
    pub fn new(secret: &[u8]) -> Self {
        Self(hmac::Key::new(hmac::HMAC_SHA256, &[b"kido custom id 1\0", secret].concat()))
    }

    fn tag(&self, id: &str, owner: Option<[u8; OWNER]>) -> hmac::Tag {
        // The length of the owner is fixed, so nothing can move between the two.
        let owner = owner.as_ref().map_or(&[][..], |owner| &owner[..]);
        hmac::sign(&self.0, &[&[u8::from(!owner.is_empty())], owner, id.as_bytes()].concat())
    }

    /// Adds a signature, in place of a [`marked`] end.
    pub fn sign(&self, id: &str, owner: Option<UserId>) -> String {
        let id = split(id).0;
        let owner = owner.map(|owner| owner.get().to_be_bytes());
        let tag = self.tag(id, owner);
        let tag = tag.as_ref().iter().take(TAG);
        let bytes: Vec<u8> = owner.iter().flatten().chain(tag).copied().collect();
        format!("{id}{MARK}{}", URL_SAFE_NO_PAD.encode(bytes))
    }

    pub fn check(&self, custom_id: &str, user: UserId) -> Verdict {
        let (id, Some(signature)) = split(custom_id) else { return Verdict::Fine };
        let Ok(bytes) = URL_SAFE_NO_PAD.decode(signature) else { return Verdict::Forged };
        let Some((owner, tag)) = bytes.len().checked_sub(TAG).and_then(|at| bytes.split_at_checked(at)) else {
            return Verdict::Forged;
        };
        let owner = match owner.try_into() {
            Ok(owner) => Some(owner),
            Err(_) if owner.is_empty() => None,
            Err(_) => return Verdict::Forged,
        };
        let right = self.tag(id, owner);
        // Compares in the same time wherever the difference is.
        let differs = right.as_ref().iter().zip(tag).fold(0, |differs, (a, b)| differs | (a ^ b));
        match owner {
            _ if differs != 0 => Verdict::Forged,
            Some(owner) if u64::from_be_bytes(owner) != user.get() => Verdict::NotYours,
            _ => Verdict::Fine,
        }
    }
}

/// The custom ID and its signature.
pub(crate) fn split(custom_id: &str) -> (&str, Option<&str>) {
    custom_id.split_once(MARK).map_or((custom_id, None), |(id, signature)| (id, Some(signature)))
}

/// Marks an ID that still has to be signed.
pub(crate) fn marked(id: &str) -> String {
    format!("{id}{MARK}")
}

/// Whether the ID is [`marked`].
pub(crate) fn is_marked(id: &str) -> bool {
    id.ends_with(MARK)
}

/// What a signature claims, without checking it.
pub(crate) fn claims(custom_id: &str) -> Sign {
    /// Length of a tag without an owner, as text.
    const SHORT: usize = TAG / 3 * 4;
    match split(custom_id).1 {
        None => Sign::No,
        Some(signature) if signature.len() <= SHORT => Sign::Value,
        Some(_) => Sign::Owner,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nobody_else_can_make_one() {
        let (signer, mia, tom) = (Signer::new(b"secret"), UserId::new(8), UserId::new(9));
        let (open, owned) = (signer.sign("buy:5", None), signer.sign("buy:5", Some(mia)));
        assert_eq!((open.len(), owned.len()), (5 + 2 + 16, 5 + 2 + 27));
        assert_eq!((claims("buy:5"), claims(&open), claims(&owned)), (Sign::No, Sign::Value, Sign::Owner));
        assert_eq!((signer.check(&open, mia), signer.check(&open, tom)), (Verdict::Fine, Verdict::Fine));
        assert_eq!((signer.check(&owned, mia), signer.check(&owned, tom)), (Verdict::Fine, Verdict::NotYours));
        for forged in [
            open.replace("buy:5", "buy:6"),
            owned.replace("buy:5", "buy:6"),
            Signer::new(b"other").sign("buy:5", Some(mia)),
            "buy:5%~".to_owned(),
            "buy:5%~AAAA".to_owned(),
            "buy:5%~%%%".to_owned(),
            format!("{open}AAAA"),
        ] {
            assert_eq!(signer.check(&forged, mia), Verdict::Forged, "{forged}");
        }
        assert_eq!(signer.sign(&marked("buy:5"), None), open);
        assert_eq!(signer.sign(&owned, None), open);
    }
}
