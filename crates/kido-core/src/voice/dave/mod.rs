//! End-to-end encryption of calls, which Discord calls DAVE. Follows the
//! [protocol's whitepaper](https://daveprotocol.com).

mod frame;
mod group;

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use tokio::time::Instant;

pub(super) use self::frame::SILENCE;
use self::frame::{Decryptor, Encryptor, KEEP};
use self::group::{Committed, Group, GroupError};
use super::protocol::{self, Dave, Outgoing};
use crate::model::{ChannelId, UserId};

/// Transitions that Discord announced and has not started yet. There are never many.
const MOST_PREPARED: usize = 16;
/// This transition does not wait for the others in the call.
const AT_ONCE: u16 = 0;

/// The keys in use, for whatever sends and receives sound.
#[derive(Default)]
pub(super) struct Keys {
    sender: Mutex<Sender>,
    receivers: Mutex<Receivers>,
}

#[derive(Default)]
enum Sender {
    /// Not agreed yet, so nothing may be sent.
    #[default]
    Unknown,
    /// Somebody in the call cannot encrypt, so Discord switched it off for all.
    Plain,
    Encrypted(Encryptor),
}

struct Receivers {
    keys: HashMap<UserId, Vec<(Decryptor, Option<Instant>)>>,
    /// Until when sound without encryption is accepted.
    plain: Plain,
}

#[derive(Clone, Copy)]
enum Plain {
    Always,
    Until(Instant),
}

impl Default for Receivers {
    fn default() -> Self {
        Self { keys: HashMap::new(), plain: Plain::Always }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // Nothing panics while holding these locks.
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Keys {
    /// Encrypts a frame for the others in the call. `None` if there is no key yet, and the frame must not be sent.
    pub fn encrypt(&self, frame: &mut Vec<u8>) -> Option<()> {
        match &mut *lock(&self.sender) {
            Sender::Unknown => None,
            Sender::Plain => Some(()),
            Sender::Encrypted(encryptor) => encryptor.encrypt(frame),
        }
    }

    /// Whether sound can be sent.
    pub fn can_send(&self) -> bool {
        !matches!(*lock(&self.sender), Sender::Unknown)
    }

    /// Decrypts a frame of somebody. `None` if it is not from them, or came before.
    pub fn decrypt(&self, user: UserId, frame: &[u8]) -> Option<Vec<u8>> {
        // Discord's servers add these, and they have no key.
        if frame == SILENCE {
            return Some(frame.to_vec());
        }
        let mut receivers = lock(&self.receivers);
        let now = Instant::now();
        let plain = match receivers.plain {
            Plain::Always => true,
            Plain::Until(end) => now < end,
        };
        if plain && !frame::is_encrypted(frame) {
            return Some(frame.to_vec());
        }
        let keys = receivers.keys.get_mut(&user)?;
        keys.retain(|(_, end)| end.is_none_or(|end| now < end));
        keys.iter_mut().rev().find_map(|(decryptor, _)| decryptor.decrypt(frame))
    }

    fn receive_with(&self, secrets: &[(UserId, Vec<u8>)]) {
        let mut receivers = lock(&self.receivers);
        let now = Instant::now();
        // Frames that are still on their way have the old keys.
        for keys in receivers.keys.values_mut() {
            keys.retain(|(_, end)| end.is_none_or(|end| now < end));
            keys.iter_mut().for_each(|(_, end)| _ = end.get_or_insert(now + KEEP));
        }
        receivers.keys.retain(|_, keys| !keys.is_empty());
        for (user, secret) in secrets {
            receivers.keys.entry(*user).or_default().push((Decryptor::new(secret), None));
        }
    }

    fn accept_plain(&self, plain: Plain) {
        lock(&self.receivers).plain = plain;
    }

    fn send_with(&self, sender: Sender) {
        *lock(&self.sender) = sender;
    }
}

/// What to do once everybody is ready.
struct Prepared {
    transition: u16,
    version: u16,
    /// The new key, if the group has a new epoch.
    encryptor: Option<Encryptor>,
}

/// This client's side of the protocol in one voice session.
pub(super) struct Session {
    user: UserId,
    group: Group,
    keys: Arc<Keys>,
    prepared: Vec<Prepared>,
}

impl Session {
    pub fn new(channel: ChannelId, user: UserId, keys: Arc<Keys>) -> Result<Self, GroupError> {
        Ok(Self { user, group: Group::new(channel, user)?, keys, prepared: Vec::new() })
    }

    /// Begins with the version that Discord chose. Returns what to send.
    pub fn start(&mut self, version: u16) -> Result<Vec<Outgoing>, GroupError> {
        self.prepared.clear();
        if version == 0 {
            self.keys.accept_plain(Plain::Always);
            self.keys.send_with(Sender::Plain);
            return Ok(Vec::new());
        }
        self.keys.accept_plain(Plain::Until(Instant::now() + KEEP));
        self.keys.send_with(Sender::Unknown);
        self.new_group()
    }

    fn new_group(&mut self) -> Result<Vec<Outgoing>, GroupError> {
        Ok(vec![protocol::key_package(&self.group.reset()?)])
    }

    pub fn joined(&mut self, user: UserId) {
        self.group.joined(user);
    }

    pub fn left(&mut self, user: UserId) {
        self.group.left(user);
    }

    /// Digits to compare with others in the call.
    pub fn code(&self) -> Option<String> {
        self.group.code()
    }

    /// Follows a message and returns what to answer. An error means that this client cannot take part at all.
    pub fn handle(&mut self, message: Dave) -> Result<Vec<Outgoing>, GroupError> {
        match message {
            Dave::PrepareEpoch { epoch: 1, .. } => self.new_group(),
            Dave::PrepareEpoch { .. } => Ok(Vec::new()),
            Dave::PrepareTransition { transition, version } => {
                Ok(self.prepare(Prepared { transition, version, encryptor: None }))
            }
            Dave::ExecuteTransition { transition } => {
                self.execute(transition);
                Ok(Vec::new())
            }
            Dave::ExternalSender(sender) => {
                if let Err(error) = self.group.set_external_sender(&sender) {
                    tracing::warn!("ignored an external sender for the encryption of a call: {error}");
                }
                Ok(Vec::new())
            }
            Dave::Proposals(proposals) => match self.group.propose(&proposals) {
                Ok(message) => Ok(message.iter().map(|message| protocol::commit_welcome(message)).collect()),
                Err(error) => {
                    tracing::warn!("ignored proposals for the encryption of a call: {error}");
                    Ok(Vec::new())
                }
            },
            Dave::Commit { transition, message } => match self.group.commit(&message) {
                Ok(Committed::Ignored) => Ok(Vec::new()),
                Ok(Committed::NewEpoch) => self.new_epoch(transition),
                Err(error) => self.recover(transition, error),
            },
            Dave::Welcome { transition, message } => match self.group.welcome(&message) {
                Ok(()) => self.new_epoch(transition),
                Err(error) => self.recover(transition, error),
            },
        }
    }

    /// Asks Discord to be added to the group again.
    fn recover(&mut self, transition: u16, error: GroupError) -> Result<Vec<Outgoing>, GroupError> {
        tracing::warn!("the encryption of a call starts over: {error}");
        let mut answers = vec![protocol::invalid_commit_welcome(transition)];
        answers.extend(self.new_group()?);
        Ok(answers)
    }

    fn new_epoch(&mut self, transition: u16) -> Result<Vec<Outgoing>, GroupError> {
        let mut secrets = self.group.secrets()?;
        let own = secrets.iter().position(|(user, _)| *user == self.user).map(|index| secrets.swap_remove(index));
        self.keys.receive_with(&secrets);
        let encryptor = own.and_then(|(_, secret)| Encryptor::new(&secret));
        Ok(self.prepare(Prepared { transition, version: protocol::DAVE_VERSION, encryptor }))
    }

    fn prepare(&mut self, prepared: Prepared) -> Vec<Outgoing> {
        let transition = prepared.transition;
        if prepared.version == 0 {
            self.keys.accept_plain(Plain::Always);
        }
        if self.prepared.len() >= MOST_PREPARED {
            self.prepared.remove(0);
        }
        self.prepared.push(prepared);
        if transition == AT_ONCE {
            self.execute(transition);
            return Vec::new();
        }
        vec![protocol::transition_ready(transition)]
    }

    fn execute(&mut self, transition: u16) {
        let Some(index) = self.prepared.iter().rposition(|prepared| prepared.transition == transition) else {
            tracing::debug!(transition, "an unknown transition of the encryption of a call");
            return;
        };
        // The ones before it are outdated.
        let Some(Prepared { version, encryptor, .. }) = self.prepared.drain(..=index).next_back() else { return };
        if version == 0 {
            self.keys.accept_plain(Plain::Always);
            self.keys.send_with(Sender::Plain);
            return;
        }
        self.keys.accept_plain(Plain::Until(Instant::now() + KEEP));
        match encryptor {
            Some(encryptor) => self.keys.send_with(Sender::Encrypted(encryptor)),
            // A new group is about to have keys. Until then, nothing may go out without encryption.
            None if matches!(*lock(&self.keys.sender), Sender::Plain) => self.keys.send_with(Sender::Unknown),
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::group::testing::{Discord, append, split};
    use super::*;

    fn session(user: u64, others: &[u64], discord: &Discord) -> (Session, Vec<u8>) {
        let mut session = Session::new(Discord::CHANNEL.into(), user.into(), Arc::default()).unwrap();
        others.iter().for_each(|&other| session.joined(other.into()));
        let first = session.start(1).unwrap();
        assert!(!session.keys.can_send());
        session.handle(Dave::ExternalSender(discord.external_sender())).unwrap();
        (session, package(&first))
    }

    fn package(messages: &[Outgoing]) -> Vec<u8> {
        let Some(Outgoing::Binary(message)) = messages.last() else { panic!("no key package") };
        assert_eq!(message[0], 26);
        message[1..].to_vec()
    }

    fn commit(answers: Vec<Outgoing>) -> (Vec<u8>, Vec<u8>) {
        let [Outgoing::Binary(message)] = answers.as_slice() else { panic!("no commit") };
        assert_eq!(message[0], 28);
        split(&message[1..])
    }

    fn assert_hears(from: &Session, to: &Session) {
        let mut frame = b"sound".to_vec();
        from.keys.encrypt(&mut frame).unwrap();
        assert_ne!(frame, b"sound");
        assert_eq!(to.keys.decrypt(from.user, &frame).unwrap(), b"sound");
        assert!(to.keys.decrypt(77.into(), &frame).is_none());
    }

    fn pair(discord: &mut Discord) -> (Session, Session) {
        let (mut one, _) = session(1, &[2], discord);
        let (mut two, package) = session(2, &[1], discord);
        let (message, welcome) = commit(one.handle(Dave::Proposals(append(vec![discord.add(&package)]))).unwrap());
        assert!(one.handle(Dave::Commit { transition: 0, message }).unwrap().is_empty());
        assert!(two.handle(Dave::Welcome { transition: 0, message: welcome }).unwrap().is_empty());
        discord.epoch = 1;
        assert_hears(&one, &two);
        assert_hears(&two, &one);
        (one, two)
    }

    #[tokio::test(start_paused = true)]
    async fn old_keys_work_until_everybody_has_the_new_ones() {
        let mut discord = Discord::new();
        let (mut one, mut two) = pair(&mut discord);
        one.joined(3.into());
        two.joined(3.into());
        let (mut three, package) = session(3, &[1, 2], &discord);
        let proposals = append(vec![discord.add(&package)]);
        let (message, welcome) = commit(one.handle(Dave::Proposals(proposals.clone())).unwrap());
        two.handle(Dave::Proposals(proposals)).unwrap();
        let ready = vec![protocol::transition_ready(5)];
        assert_eq!(one.handle(Dave::Commit { transition: 5, message: message.clone() }).unwrap(), ready);
        assert_hears(&one, &two);
        assert_eq!(two.handle(Dave::Commit { transition: 5, message }).unwrap(), ready);
        assert_eq!(three.handle(Dave::Welcome { transition: 5, message: welcome }).unwrap(), ready);
        assert!(!three.keys.can_send());
        assert_hears(&one, &two);

        let mut late = b"late".to_vec();
        two.keys.encrypt(&mut late).unwrap();
        one.handle(Dave::ExecuteTransition { transition: 5 }).unwrap();
        three.handle(Dave::ExecuteTransition { transition: 5 }).unwrap();
        for (from, to) in [(&one, &two), (&one, &three), (&three, &one), (&three, &two), (&two, &one)] {
            assert_hears(from, to);
        }
        assert_eq!(one.keys.decrypt(2.into(), &late).unwrap(), b"late");
        two.keys.encrypt(&mut late).unwrap();
        tokio::time::advance(KEEP).await;
        assert!(one.keys.decrypt(2.into(), &late).is_none());
        assert_eq!(one.code(), three.code());
    }

    #[tokio::test(start_paused = true)]
    async fn encryption_can_be_switched_off_and_on() {
        let mut discord = Discord::new();
        let (mut one, two) = pair(&mut discord);
        let plain = |session: &Session| session.keys.decrypt(2.into(), b"plain").is_some();
        assert!(plain(&one));
        tokio::time::advance(KEEP).await;
        assert!(!plain(&one), "the server could slip in sound");
        assert!(one.keys.decrypt(2.into(), &SILENCE).is_some());

        let ready = one.handle(Dave::PrepareTransition { transition: 3, version: 0 }).unwrap();
        assert_eq!(ready, [protocol::transition_ready(3)]);
        assert!(plain(&one));
        assert_hears(&one, &two);
        one.handle(Dave::ExecuteTransition { transition: 9 }).unwrap();
        assert_hears(&one, &two);
        one.handle(Dave::ExecuteTransition { transition: 3 }).unwrap();
        let mut frame = b"plain".to_vec();
        one.keys.encrypt(&mut frame).unwrap();
        assert_eq!(frame, b"plain");

        // Back to encryption, with a new group.
        package(&one.handle(Dave::PrepareEpoch { epoch: 1, version: 1 }).unwrap());
        one.handle(Dave::PrepareTransition { transition: 0, version: 1 }).unwrap();
        assert!(!one.keys.can_send() && one.keys.encrypt(&mut frame).is_none());
    }

    #[tokio::test(start_paused = true)]
    async fn an_invalid_message_starts_over() {
        let mut discord = Discord::new();
        let (mut one, mut two) = pair(&mut discord);
        assert!(one.handle(Dave::Proposals(b"nonsense".to_vec())).unwrap().is_empty());
        let nonsense = b"nonsense".to_vec();
        let answers = one.handle(Dave::Commit { transition: 8, message: nonsense.clone() }).unwrap();
        assert_eq!((&answers[0], answers.len()), (&protocol::invalid_commit_welcome(8), 2));
        // A commit for the group that it just left is no reason to start over once more.
        assert!(one.handle(Dave::Commit { transition: 9, message: nonsense }).unwrap().is_empty());

        let proposals = append(vec![discord.remove(0), discord.add(&package(&answers))]);
        let (message, welcome) = commit(two.handle(Dave::Proposals(proposals)).unwrap());
        two.handle(Dave::Commit { transition: 0, message }).unwrap();
        one.handle(Dave::Welcome { transition: 0, message: welcome }).unwrap();
        assert_hears(&one, &two);
        assert_hears(&two, &one);
    }
}
