//! What the voice gateway sends and expects.

use std::net::IpAddr;
use std::time::Duration;

use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::value::RawValue;
use serde_json::{Value, json};

use super::udp::Mode;
use crate::model::{GuildId, Secret, UserId};

/// Highest version of the end-to-end encryption that Kido speaks.
pub(super) const DAVE_VERSION: u16 = 1;

/// A message from the voice gateway.
#[derive(Debug)]
pub(super) enum Incoming {
    Hello {
        interval: Duration,
    },
    Ready {
        ssrc: u32,
        ip: IpAddr,
        port: u16,
        modes: Vec<String>,
    },
    Session {
        mode: String,
        key: Key,
        dave_version: u16,
    },
    Speaking {
        user: UserId,
        ssrc: u32,
    },
    HeartbeatAck,
    Resumed,
    Joined(Vec<UserId>),
    Left(UserId),
    Dave(Dave),
    /// Something this version of Kido does not know or need.
    Other,
}

/// Key of the transport encryption.
pub(super) struct Key(pub [u8; 32]);

impl std::fmt::Debug for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Key(..)")
    }
}

/// A message of the end-to-end encryption.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Dave {
    PrepareTransition { transition: u16, version: u16 },
    ExecuteTransition { transition: u16 },
    PrepareEpoch { epoch: u64, version: u16 },
    ExternalSender(Vec<u8>),
    Proposals(Vec<u8>),
    Commit { transition: u16, message: Vec<u8> },
    Welcome { transition: u16, message: Vec<u8> },
}

/// The message cannot be read. Says which one, but not what was in it, because that may be a key.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
#[error("Discord sent a voice message with opcode {0:?} that cannot be read")]
pub(super) struct Unreadable(Option<u8>);

/// A message with its sequence number, which only some have.
type Numbered = (Option<u16>, Incoming);

pub(super) fn read_text(text: &str) -> Result<Numbered, Unreadable> {
    #[derive(Deserialize)]
    struct Envelope<'a> {
        op: u8,
        seq: Option<u16>,
        #[serde(borrow)]
        d: Option<&'a RawValue>,
    }
    let Envelope { op, seq, d } = serde_json::from_str(text).map_err(|_| Unreadable(None))?;
    fn read<T: DeserializeOwned>(op: u8, data: Option<&RawValue>) -> Result<T, Unreadable> {
        serde_json::from_str(data.map_or("null", RawValue::get)).map_err(|_| Unreadable(Some(op)))
    }

    #[derive(Deserialize)]
    struct Ready {
        ssrc: u32,
        ip: IpAddr,
        port: u16,
        modes: Vec<String>,
    }
    #[derive(Deserialize)]
    struct Session {
        mode: String,
        secret_key: [u8; 32],
        #[serde(default)]
        dave_protocol_version: u16,
    }
    #[derive(Deserialize)]
    struct Speaking {
        user_id: UserId,
        ssrc: u32,
    }
    #[derive(Deserialize)]
    struct Hello {
        heartbeat_interval: f64,
    }
    #[derive(Deserialize)]
    struct Joined {
        user_ids: Vec<UserId>,
    }
    #[derive(Deserialize)]
    struct Left {
        user_id: UserId,
    }
    #[derive(Deserialize)]
    struct Transition {
        transition_id: u16,
        #[serde(default)]
        protocol_version: u16,
    }
    #[derive(Deserialize)]
    struct Epoch {
        epoch: u64,
        protocol_version: u16,
    }

    let message = match op {
        2 => {
            let Ready { ssrc, ip, port, modes } = read(op, d)?;
            Incoming::Ready { ssrc, ip, port, modes }
        }
        4 => {
            let Session { mode, secret_key, dave_protocol_version } = read(op, d)?;
            Incoming::Session { mode, key: Key(secret_key), dave_version: dave_protocol_version }
        }
        // Without a user, it is an answer to our own message.
        5 => read::<Speaking>(op, d)
            .map_or(Incoming::Other, |Speaking { user_id, ssrc }| Incoming::Speaking { user: user_id, ssrc }),
        6 => Incoming::HeartbeatAck,
        8 => {
            let Hello { heartbeat_interval } = read(op, d)?;
            let interval = Duration::try_from_secs_f64(heartbeat_interval / 1000.0);
            // A gateway that asks for heartbeats all the time would keep a processor busy.
            Incoming::Hello { interval: interval.map_err(|_| Unreadable(Some(op)))?.max(Duration::from_millis(100)) }
        }
        9 => Incoming::Resumed,
        11 => Incoming::Joined(read::<Joined>(op, d)?.user_ids),
        13 => Incoming::Left(read::<Left>(op, d)?.user_id),
        21 => {
            let Transition { transition_id, protocol_version } = read(op, d)?;
            Incoming::Dave(Dave::PrepareTransition { transition: transition_id, version: protocol_version })
        }
        22 => Incoming::Dave(Dave::ExecuteTransition { transition: read::<Transition>(op, d)?.transition_id }),
        24 => {
            let Epoch { epoch, protocol_version } = read(op, d)?;
            Incoming::Dave(Dave::PrepareEpoch { epoch, version: protocol_version })
        }
        _ => Incoming::Other,
    };
    Ok((seq, message))
}

/// Binary messages start with their sequence number and opcode.
pub(super) fn read_binary(bytes: &[u8]) -> Result<Numbered, Unreadable> {
    let (&[high, low, op], data) = bytes.split_first_chunk().ok_or(Unreadable(None))?;
    let with_transition = || {
        let (id, message) = data.split_first_chunk().ok_or(Unreadable(Some(op)))?;
        Ok((u16::from_be_bytes(*id), message.to_vec()))
    };
    let message = match op {
        25 => Incoming::Dave(Dave::ExternalSender(data.to_vec())),
        27 => Incoming::Dave(Dave::Proposals(data.to_vec())),
        29 => {
            let (transition, message) = with_transition()?;
            Incoming::Dave(Dave::Commit { transition, message })
        }
        30 => {
            let (transition, message) = with_transition()?;
            Incoming::Dave(Dave::Welcome { transition, message })
        }
        _ => Incoming::Other,
    };
    Ok((Some(u16::from_be_bytes([high, low])), message))
}

/// A message to the voice gateway.
#[derive(Debug, PartialEq)]
pub(super) enum Outgoing {
    Text(Value),
    Binary(Vec<u8>),
}

pub(super) fn identify(guild: GuildId, user: UserId, session: &str, token: &Secret) -> Outgoing {
    Outgoing::Text(json!({ "op": 0, "d": {
        "server_id": guild,
        "user_id": user,
        "session_id": session,
        "token": token,
        "max_dave_protocol_version": DAVE_VERSION,
    }}))
}

/// `last` is the number of the last message that arrived.
pub(super) fn resume(guild: GuildId, session: &str, token: &Secret, last: Option<u16>) -> Outgoing {
    let last = last.map_or(-1, i32::from);
    Outgoing::Text(json!({ "op": 7, "d": {
        "server_id": guild,
        "session_id": session,
        "token": token,
        "seq_ack": last,
    }}))
}

pub(super) fn heartbeat(nonce: u64, last: Option<u16>) -> Outgoing {
    Outgoing::Text(json!({ "op": 3, "d": { "t": nonce, "seq_ack": last.map_or(-1, i32::from) } }))
}

pub(super) fn select_protocol(address: IpAddr, port: u16, mode: Mode) -> Outgoing {
    let data = json!({ "address": address, "port": port, "mode": mode.name() });
    Outgoing::Text(json!({ "op": 1, "d": { "protocol": "udp", "data": data } }))
}

/// Says that this client sends sound with a source number.
pub(super) fn speaking(ssrc: u32, speaking: bool) -> Outgoing {
    Outgoing::Text(json!({ "op": 5, "d": { "speaking": u8::from(speaking), "delay": 0, "ssrc": ssrc } }))
}

/// Whether to receive the sound of others.
pub(super) fn want_sound(want: bool) -> Outgoing {
    Outgoing::Text(json!({ "op": 15, "d": { "any": if want { 100 } else { 0 } } }))
}

pub(super) fn transition_ready(transition: u16) -> Outgoing {
    Outgoing::Text(json!({ "op": 23, "d": { "transition_id": transition } }))
}

pub(super) fn key_package(message: &[u8]) -> Outgoing {
    Outgoing::Binary([&[26], message].concat())
}

pub(super) fn commit_welcome(message: &[u8]) -> Outgoing {
    Outgoing::Binary([&[28], message].concat())
}

pub(super) fn invalid_commit_welcome(transition: u16) -> Outgoing {
    Outgoing::Text(json!({ "op": 31, "d": { "transition_id": transition } }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_messages_of_the_documentation() {
        let ready = r#"{"op":2,"d":{"ssrc":1,"ip":"127.0.0.1","port":1234,"modes":["aead_aes256_gcm_rtpsize"],"heartbeat_interval":1}}"#;
        let (None, Incoming::Ready { ssrc: 1, port: 1234, ip, modes }) = read_text(ready).unwrap() else { panic!() };
        assert_eq!((ip.to_string().as_str(), modes.len()), ("127.0.0.1", 1));

        let speaking = r#"{"op":5,"d":{"user_id":"104694319306248192","ssrc":2,"speaking":1},"seq":10}"#;
        let (Some(10), Incoming::Speaking { user, ssrc: 2 }) = read_text(speaking).unwrap() else { panic!() };
        assert_eq!(user, UserId::from(104694319306248192));
        assert!(matches!(read_text(r#"{"op":9,"d":null}"#), Ok((None, Incoming::Resumed))));
        assert!(matches!(read_text(r#"{"op":99,"d":{"new":true}}"#), Ok((None, Incoming::Other))));

        let commit = [0, 7, 29, 1, 2, 42, 43];
        let (Some(7), Incoming::Dave(dave)) = read_binary(&commit).unwrap() else { panic!() };
        assert_eq!(dave, Dave::Commit { transition: 0x0102, message: vec![42, 43] });
    }

    #[test]
    fn errors_and_debug_output_keep_keys_to_themselves() {
        let short = r#"{"op":4,"d":{"mode":"x","secret_key":[251,100,11]}}"#;
        assert_eq!(read_text(short).unwrap_err(), Unreadable(Some(4)));
        let whole = json!({ "op": 4, "d": { "mode": "x", "secret_key": vec![251; 32], "dave_protocol_version": 1 } });
        let message = read_text(&whole.to_string()).unwrap();
        assert!(!format!("{message:?}").contains("251"));
        assert_eq!(read_binary(&[0, 1]).unwrap_err(), Unreadable(None));
        assert_eq!(read_binary(&[0, 1, 30, 5]).unwrap_err(), Unreadable(Some(30)));
        assert!(read_text(r#"{"op":8,"d":{"heartbeat_interval":-5}}"#).is_err());
    }
}
