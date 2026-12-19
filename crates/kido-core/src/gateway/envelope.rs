use std::borrow::Cow;

use serde::Deserialize;
use serde_json::value::RawValue;

/// The outside of a gateway payload. The data stays unparsed until something needs it.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Envelope<'a> {
    pub opcode: u8,
    pub sequence: Option<u64>,
    pub name: Option<Cow<'a, str>>,
    pub data: &'a str,
}

impl<'a> Envelope<'a> {
    pub fn parse(text: &'a str) -> Result<Self, serde_json::Error> {
        if let Some(envelope) = Self::peek(text) {
            return Ok(envelope);
        }
        #[derive(Deserialize)]
        struct Slow<'a> {
            op: u8,
            s: Option<u64>,
            #[serde(borrow)]
            t: Option<Cow<'a, str>>,
            #[serde(borrow)]
            d: Option<&'a RawValue>,
        }
        let slow: Slow<'a> = serde_json::from_str(text)?;
        Ok(Self { opcode: slow.op, sequence: slow.s, name: slow.t, data: slow.d.map_or("null", RawValue::get) })
    }

    /// Reads `{"t":…,"s":…,"op":…,"d":…}`, the order Discord writes, without looking at the data.
    /// Skipping over the data of an unused event is most of the work it causes.
    fn peek(text: &'a str) -> Option<Self> {
        let rest = text.strip_prefix(r#"{"t":"#)?;
        let (name, rest) = match rest.strip_prefix('"') {
            Some(rest) => {
                let (name, rest) = rest.split_once('"')?;
                (Some(Cow::Borrowed(name)).filter(|name| !name.contains('\\')), rest)
            }
            None => (None, rest.strip_prefix("null")?),
        };
        let (sequence, rest) = rest.strip_prefix(r#","s":"#)?.split_once(',')?;
        let sequence = if sequence == "null" { None } else { Some(sequence.parse().ok()?) };
        let (opcode, rest) = rest.strip_prefix(r#""op":"#)?.split_once(',')?;
        let data = rest.strip_prefix(r#""d":"#)?.strip_suffix('}')?;
        Some(Self { opcode: opcode.parse().ok()?, sequence, name, data })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_ways_read_the_same() {
        let fast = r#"{"t":"MESSAGE_CREATE","s":7,"op":0,"d":{"content":"}\""}}"#;
        let slow = r#"{"op":0, "d":{"content":"}\""}, "s":7, "t":"MESSAGE_CREATE", "new":1}"#;
        assert!(Envelope::peek(fast).is_some());
        assert!(Envelope::peek(slow).is_none());
        assert_eq!(Envelope::parse(fast).unwrap(), Envelope::parse(slow).unwrap());
    }

    #[test]
    fn data_may_be_missing_or_null() {
        for text in [r#"{"t":null,"s":null,"op":11,"d":null}"#, r#"{"op":11}"#] {
            let expected = Envelope { opcode: 11, sequence: None, name: None, data: "null" };
            assert_eq!(Envelope::parse(text).unwrap(), expected);
        }
    }

    #[test]
    fn broken_payloads_are_errors() {
        for text in ["", "{", "[]", r#"{"t":"X","s":1}"#, r#"{"t":"X","s":-1,"op":0,"d":1}"#] {
            assert!(Envelope::parse(text).is_err(), "{text}");
        }
    }
}
