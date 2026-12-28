//! What a shard does next, decided without any I/O so every case can be tested.

use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::json;

use super::GatewayError;
use super::envelope::Envelope;
use crate::model::Intents;
use crate::model::presence::UpdatePresence;

/// Who the shard is. Sent when it identifies.
#[derive(Clone)]
pub(super) struct Identity {
    pub token: Box<str>,
    pub intents: Intents,
    pub shard: u32,
    pub total: u32,
    pub presence: Option<UpdatePresence>,
}

/// A session that outlives its connection.
#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Session {
    pub id: Box<str>,
    url: Box<str>,
    pub sequence: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Phase {
    /// Waiting for hello.
    Connecting,
    /// Waiting for a turn to identify, or for `READY`.
    Identifying,
    /// Receiving missed events until `RESUMED`.
    Resuming,
    Connected,
}

/// What to do after a payload.
#[derive(Debug, PartialEq)]
pub(super) enum Step {
    Nothing,
    /// Send heartbeats at this interval, then resume with this payload, or identify if there is none.
    Greet {
        interval: Duration,
        resume: Option<String>,
    },
    /// Send a heartbeat now.
    Heartbeat(String),
    /// A heartbeat arrived.
    Acknowledged,
    /// Pass the event on.
    Event,
    /// Open a new connection.
    Reconnect,
}

pub(super) struct Machine {
    identity: Identity,
    session: Option<Session>,
    pub phase: Phase,
    /// Whether the last heartbeat has not been answered yet.
    unanswered: bool,
    /// Attempts to resume that failed in a row.
    failed_resumes: u8,
}

/// Failed attempts to resume after which the session is given up. With the waits between them, this lasts
/// through a short loss of the network.
const MAX_FAILED_RESUMES: u8 = 6;

impl Machine {
    pub fn new(identity: Identity) -> Self {
        Self { identity, session: None, phase: Phase::Connecting, unanswered: false, failed_resumes: 0 }
    }

    /// Continues a session of another process, or forgets the one from before.
    pub fn continue_from(&mut self, session: Option<Session>) {
        self.session = session;
        self.failed_resumes = 0;
    }

    pub fn session(&self) -> Option<&Session> {
        self.session.as_ref()
    }

    /// Where to connect to continue the session. `None` means the normal address.
    pub fn resume_url(&self) -> Option<&str> {
        self.session.as_ref().map(|session| &*session.url)
    }

    /// Call after opening a connection.
    pub fn opened(&mut self) {
        self.phase = Phase::Connecting;
        self.unanswered = false;
    }

    /// Call when a connection could not be opened or was lost before it was ready.
    pub fn failed(&mut self) {
        if self.phase == Phase::Connected || self.session.is_none() {
            return;
        }
        self.failed_resumes += 1;
        if self.failed_resumes >= MAX_FAILED_RESUMES {
            self.session = None;
            self.failed_resumes = 0;
        }
    }

    /// Remembers a presence for the next identify.
    pub fn set_presence(&mut self, presence: UpdatePresence) {
        self.identity.presence = Some(presence);
    }

    pub fn identify(&self) -> String {
        let mut data = json!({
            "token": self.identity.token,
            "intents": self.identity.intents,
            "shard": [self.identity.shard, self.identity.total],
            "properties": { "os": std::env::consts::OS, "browser": "kido", "device": "kido" },
        });
        if let (Some(presence), Some(data)) = (&self.identity.presence, data.as_object_mut()) {
            data.insert("presence".to_owned(), json!(presence));
        }
        json!({ "op": 2, "d": data }).to_string()
    }

    fn heartbeat(&self) -> String {
        json!({ "op": 1, "d": self.session.as_ref().map(|session| session.sequence) }).to_string()
    }

    /// The next heartbeat. `None` if the last one was never answered, which means the connection is dead.
    ///
    /// While events wait because handlers are busy, the answer may be waiting behind them, so it
    /// proves nothing (`behind`).
    pub fn heartbeat_due(&mut self, behind: bool) -> Option<String> {
        if self.unanswered && !behind {
            return None;
        }
        self.unanswered = true;
        Some(self.heartbeat())
    }

    /// Handles a payload.
    pub fn receive(&mut self, payload: &Envelope<'_>) -> Result<Step, serde_json::Error> {
        Ok(match payload.opcode {
            0 => {
                if let (Some(session), Some(sequence)) = (&mut self.session, payload.sequence) {
                    session.sequence = sequence;
                }
                match payload.name.as_deref() {
                    Some("READY") => {
                        #[derive(Deserialize)]
                        struct Ready {
                            session_id: Box<str>,
                            resume_gateway_url: Box<str>,
                        }
                        let ready: Ready = serde_json::from_str(payload.data)?;
                        self.session = Some(Session {
                            id: ready.session_id,
                            url: ready.resume_gateway_url,
                            sequence: payload.sequence.unwrap_or(0),
                        });
                        self.connected();
                    }
                    Some("RESUMED") => self.connected(),
                    _ => {}
                }
                Step::Event
            }
            1 => Step::Heartbeat(self.heartbeat()),
            7 => Step::Reconnect,
            9 => {
                if payload.data != "true" {
                    self.session = None;
                }
                Step::Reconnect
            }
            10 => {
                #[derive(Deserialize)]
                struct Hello {
                    heartbeat_interval: u64,
                }
                let hello: Hello = serde_json::from_str(payload.data)?;
                let resume = self.session.as_ref().map(|session| {
                    let data =
                        json!({ "token": self.identity.token, "session_id": session.id, "seq": session.sequence });
                    json!({ "op": 6, "d": data }).to_string()
                });
                self.phase = if resume.is_some() { Phase::Resuming } else { Phase::Identifying };
                Step::Greet { interval: Duration::from_millis(hello.heartbeat_interval.max(1)), resume }
            }
            11 => {
                self.unanswered = false;
                Step::Acknowledged
            }
            // Opcodes added after this version of Kido.
            _ => Step::Nothing,
        })
    }

    fn connected(&mut self) {
        self.phase = Phase::Connected;
        self.failed_resumes = 0;
    }

    /// Handles a close code. An error means that connecting again would fail the same way.
    pub fn closed(&mut self, code: Option<u16>) -> Result<(), GatewayError> {
        match code {
            Some(4004) => return Err(GatewayError::InvalidToken),
            Some(4010) => {
                return Err(GatewayError::InvalidShard { shard: self.identity.shard, total: self.identity.total });
            }
            Some(4011) => return Err(GatewayError::ShardingRequired),
            Some(4012) => return Err(GatewayError::InvalidVersion),
            Some(4013) => return Err(GatewayError::InvalidIntents(self.identity.intents)),
            Some(4014) => return Err(GatewayError::DisallowedIntents(self.identity.intents & Intents::PRIVILEGED)),
            // The session is gone. 1000 and 1001 end it only when the bot sends them. From Discord they come when a
            // server restarts, and resuming works or is refused.
            Some(4007 | 4009) => self.session = None,
            _ => {}
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn machine() -> Machine {
        let intents = Intents::GUILDS | Intents::MESSAGE_CONTENT;
        Machine::new(Identity { token: "secret".into(), intents, shard: 1, total: 4, presence: None })
    }

    fn receive(machine: &mut Machine, payload: serde_json::Value) -> Step {
        machine.receive(&Envelope::parse(&payload.to_string()).unwrap()).unwrap()
    }

    fn hello(machine: &mut Machine) -> Step {
        machine.opened();
        receive(machine, json!({ "op": 10, "d": { "heartbeat_interval": 100 } }))
    }

    fn ready(machine: &mut Machine) {
        hello(machine);
        let data = json!({ "session_id": "s", "resume_gateway_url": "wss://resume" });
        assert_eq!(receive(machine, json!({ "op": 0, "t": "READY", "s": 1, "d": data })), Step::Event);
        assert_eq!(machine.phase, Phase::Connected);
    }

    fn resumes(machine: &mut Machine) -> bool {
        matches!(hello(machine), Step::Greet { resume: Some(_), .. })
    }

    fn json(text: &str) -> serde_json::Value {
        serde_json::from_str(text).unwrap()
    }

    #[test]
    fn identifies_with_shard_and_presence() {
        let mut machine = machine();
        assert_eq!(hello(&mut machine), Step::Greet { interval: Duration::from_millis(100), resume: None });
        machine.set_presence(UpdatePresence::default());
        let identify = json(&machine.identify());
        assert_eq!((&identify["op"], &identify["d"]["shard"]), (&json!(2), &json!([1, 4])));
        assert_eq!(identify["d"]["intents"], 1 | 1 << 15);
        assert_eq!(identify["d"]["presence"]["status"], "online");
    }

    #[test]
    fn resumes_with_the_last_sequence_number() {
        let mut machine = machine();
        ready(&mut machine);
        receive(&mut machine, json!({ "op": 0, "t": "NEW_THING", "s": 41, "d": {} }));
        machine.closed(None).unwrap();
        assert_eq!(machine.resume_url(), Some("wss://resume"));
        let Step::Greet { resume: Some(resume), .. } = hello(&mut machine) else { panic!("did not resume") };
        assert_eq!(json(&resume), json!({ "op": 6, "d": { "token": "secret", "session_id": "s", "seq": 41 } }));
        assert_eq!(machine.phase, Phase::Resuming);
        receive(&mut machine, json!({ "op": 0, "t": "RESUMED", "s": 42, "d": {} }));
        assert_eq!(machine.phase, Phase::Connected);
    }

    #[test]
    fn an_invalid_session_is_dropped_unless_discord_says_otherwise() {
        let mut machine = machine();
        ready(&mut machine);
        assert_eq!(receive(&mut machine, json!({ "op": 9, "d": true })), Step::Reconnect);
        assert!(resumes(&mut machine));
        assert_eq!(receive(&mut machine, json!({ "op": 9, "d": false })), Step::Reconnect);
        assert!(!resumes(&mut machine));
        assert_eq!(machine.resume_url(), None);
    }

    #[test]
    fn a_missing_answer_means_the_connection_is_dead() {
        let mut machine = machine();
        ready(&mut machine);
        assert_eq!(json(&machine.heartbeat_due(false).unwrap()), json!({ "op": 1, "d": 1 }));
        // The answer may be stuck behind events that wait for handlers.
        assert!(machine.heartbeat_due(true).is_some());
        assert_eq!(machine.heartbeat_due(false), None);
        assert!(resumes(&mut machine));
        assert!(machine.heartbeat_due(false).is_some());
        assert_eq!(receive(&mut machine, json!({ "op": 11 })), Step::Acknowledged);
        assert!(machine.heartbeat_due(false).is_some());
    }

    #[test]
    fn answers_heartbeat_requests() {
        let step = receive(&mut machine(), json!({ "op": 1, "d": null }));
        assert_eq!(step, Step::Heartbeat(r#"{"d":null,"op":1}"#.to_owned()));
    }

    #[test]
    fn every_close_code_has_its_documented_effect() {
        for code in [1000, 1001, 1006, 4000, 4001, 4002, 4003, 4005, 4008, 4999] {
            let mut machine = machine();
            ready(&mut machine);
            machine.closed(Some(code)).unwrap();
            assert!(resumes(&mut machine), "{code}");
        }
        for code in [4007, 4009] {
            let mut machine = machine();
            ready(&mut machine);
            machine.closed(Some(code)).unwrap();
            assert!(!resumes(&mut machine), "{code}");
        }
        for code in [4004, 4010, 4011, 4012, 4013, 4014] {
            assert!(machine().closed(Some(code)).is_err(), "{code}");
        }
        let error = machine().closed(Some(4014)).unwrap_err().to_string();
        assert!(error.contains("MESSAGE_CONTENT") && !error.contains("GUILDS"), "{error}");
    }

    #[test]
    fn gives_up_a_session_that_cannot_be_resumed() {
        let mut machine = machine();
        ready(&mut machine);
        for _ in 0..MAX_FAILED_RESUMES {
            assert!(resumes(&mut machine));
            machine.failed();
        }
        assert!(!resumes(&mut machine));
    }

    #[test]
    fn unknown_opcodes_are_ignored() {
        assert_eq!(receive(&mut machine(), json!({ "op": 99, "d": [1] })), Step::Nothing);
    }
}
