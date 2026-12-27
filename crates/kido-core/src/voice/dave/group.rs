//! The group that agrees on keys: Messaging Layer Security (RFC 9420) with the rules of Discord's DAVE protocol.
//!
//! Everything here comes from the voice gateway, which must not be able to let a stranger listen. So each check of
//! the protocol's whitepaper is made before anything is used.

use std::collections::{BTreeSet, HashSet};

use openmls::ciphersuite::hash_ref::ProposalRef;
use openmls::prelude::tls_codec::{Deserialize as _, Serialize as _};
use openmls::prelude::*;
use openmls_basic_credential::SignatureKeyPair;
use openmls_rust_crypto::{MemoryStorage, RustCrypto};

use crate::model::{ChannelId, UserId};

/// The only one that version 1 of DAVE allows.
const SUITE: Ciphersuite = Ciphersuite::MLS_128_DHKEMP256_AES128GCM_SHA256_P256;
const LABEL: &str = "Discord Secure Frames v0";
/// Commits of our own that Discord may still pick in the same epoch.
const MOST_COMMITS: usize = 16;

/// A message of the group cannot be used. The text is for logs and holds no secrets.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub(in crate::voice) struct GroupError(String);

fn wrong(reason: impl std::fmt::Display) -> GroupError {
    GroupError(reason.to_string())
}

/// Where the library keeps the keys of one state of the group. Work happens on copies, so a message that turns out
/// to be wrong halfway changes nothing.
#[derive(Default)]
struct Vault {
    crypto: RustCrypto,
    storage: MemoryStorage,
}

impl OpenMlsProvider for Vault {
    type CryptoProvider = RustCrypto;
    type RandProvider = RustCrypto;
    type StorageProvider = MemoryStorage;

    fn storage(&self) -> &MemoryStorage {
        &self.storage
    }

    fn crypto(&self) -> &RustCrypto {
        &self.crypto
    }

    fn rand(&self) -> &RustCrypto {
        &self.crypto
    }
}

impl Clone for Vault {
    fn clone(&self) -> Self {
        let values = self.storage.values.read().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        Self { crypto: RustCrypto::default(), storage: MemoryStorage { values: values.into() } }
    }
}

/// One state of the group with its keys.
struct State {
    vault: Vault,
    group: MlsGroup,
}

impl State {
    fn copy(&self) -> Result<Self, GroupError> {
        Self::load(self.vault.clone(), self.group.group_id())
    }

    fn load(vault: Vault, id: &GroupId) -> Result<Self, GroupError> {
        let group = MlsGroup::load(&vault.storage, id).map_err(wrong)?.ok_or_else(|| wrong("the group is gone"))?;
        Ok(Self { vault, group })
    }

    fn with_proposals(&self, proposals: &[QueuedProposal]) -> Result<Self, GroupError> {
        let mut state = self.copy()?;
        for proposal in proposals {
            state.group.store_pending_proposal(&state.vault.storage, proposal.clone()).map_err(wrong)?;
        }
        Ok(state)
    }

    fn members(&self) -> Result<BTreeSet<UserId>, GroupError> {
        let mut members = BTreeSet::new();
        for member in self.group.members() {
            if !members.insert(user_of(&member.credential)?) {
                return Err(wrong("a user is in the group twice"));
            }
        }
        Ok(members)
    }
}

fn user_of(credential: &Credential) -> Result<UserId, GroupError> {
    if credential.credential_type() != CredentialType::Basic {
        return Err(wrong("a member has an unknown kind of credential"));
    }
    let id = credential.serialized_content().try_into().map_err(|_| wrong("a member is not a Discord user"))?;
    Ok(u64::from_be_bytes(id).into())
}

/// What a commit did.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Committed {
    /// The group has new keys.
    NewEpoch,
    /// It is for a group that this client has just left.
    Ignored,
}

pub(super) struct Group {
    id: GroupId,
    user: UserId,
    signer: SignatureKeyPair,
    external: Option<ExternalSender>,
    /// Who is in the call. Nobody else may be added.
    present: HashSet<UserId>,
    /// Keys of the last key package.
    joining: Option<Vault>,
    state: Option<State>,
    /// Whether others share the state. Before, it is a draft with only this client in it.
    established: bool,
    proposals: Vec<QueuedProposal>,
    /// Commits of our own in this epoch, and the state that each leads to.
    commits: Vec<(Vec<u8>, State)>,
}

impl Group {
    pub fn new(channel: ChannelId, user: UserId) -> Result<Self, GroupError> {
        Ok(Self {
            id: GroupId::from_slice(&channel.get().to_be_bytes()),
            user,
            signer: SignatureKeyPair::new(SUITE.signature_algorithm()).map_err(wrong)?,
            external: None,
            present: HashSet::from([user]),
            joining: None,
            state: None,
            established: false,
            proposals: Vec::new(),
            commits: Vec::new(),
        })
    }

    pub fn joined(&mut self, user: UserId) {
        self.present.insert(user);
    }

    pub fn left(&mut self, user: UserId) {
        if user != self.user {
            self.present.remove(&user);
        }
    }

    fn credential(&self) -> CredentialWithKey {
        CredentialWithKey {
            credential: BasicCredential::new(self.user.get().to_be_bytes().to_vec()).into(),
            signature_key: self.signer.public().into(),
        }
    }

    fn capabilities() -> Capabilities {
        let credentials = [CredentialType::Basic];
        Capabilities::new(Some(&[ProtocolVersion::Mls10]), Some(&[SUITE]), None, None, Some(&credentials))
    }

    /// Forgets the group, to be added again with the returned key package.
    pub fn reset(&mut self) -> Result<Vec<u8>, GroupError> {
        self.clear();
        self.draft()?;
        let vault = Vault::default();
        let package = KeyPackage::builder()
            // Discord accepts only packages that never expire.
            .key_package_lifetime(Lifetime::init(0, u64::MAX))
            .leaf_node_capabilities(Self::capabilities())
            .build(SUITE, &vault, &self.signer, self.credential())
            .map_err(wrong)?;
        self.joining = Some(vault);
        package.key_package().tls_serialize_detached().map_err(wrong)
    }

    fn clear(&mut self) {
        self.state = None;
        self.established = false;
        self.proposals.clear();
        self.commits.clear();
    }

    /// Starts a group with only this client in it, in case there is none yet.
    fn draft(&mut self) -> Result<(), GroupError> {
        let Some(external) = self.external.clone() else { return Ok(()) };
        self.clear();
        let senders = Extension::ExternalSenders(vec![external]);
        let vault = Vault::default();
        let group = MlsGroup::builder()
            .with_group_id(self.id.clone())
            .ciphersuite(SUITE)
            .with_group_context_extensions(Extensions::single(senders).map_err(wrong)?)
            .with_wire_format_policy(PURE_PLAINTEXT_WIRE_FORMAT_POLICY)
            .use_ratchet_tree_extension(true)
            .with_capabilities(Self::capabilities())
            .lifetime(Lifetime::init(0, u64::MAX))
            .build(&vault, &self.signer, self.credential())
            .map_err(wrong)?;
        self.state = Some(State { vault, group });
        Ok(())
    }

    /// Learns who may propose members, which is Discord.
    pub fn set_external_sender(&mut self, bytes: &[u8]) -> Result<(), GroupError> {
        let external = ExternalSender::tls_deserialize_exact(bytes).map_err(wrong)?;
        if self.external.as_ref() == Some(&external) && self.state.is_some() {
            return Ok(());
        }
        if self.established {
            return Err(wrong("the external sender cannot change while the group exists"));
        }
        self.external = Some(external);
        self.draft()
    }

    /// Takes in proposals or takes them back, and commits to all that are left. Returns the message for Discord.
    pub fn propose(&mut self, bytes: &[u8]) -> Result<Option<Vec<u8>>, GroupError> {
        let Some(state) = &self.state else { return Ok(None) };
        let mut proposals = self.proposals.clone();
        match bytes.split_first() {
            Some((0, mut messages)) => {
                let messages = Vec::<MlsMessageIn>::tls_deserialize(&mut messages).map_err(wrong)?;
                let mut state = state.copy()?;
                for message in messages {
                    let proposal = self.check_proposal(&mut state, message)?;
                    if proposals.iter().any(|known| same(known, &proposal)) {
                        return Err(wrong("a proposal came twice"));
                    }
                    proposals.push(proposal);
                }
            }
            Some((1, mut references)) => {
                for reference in Vec::<ProposalRef>::tls_deserialize(&mut references).map_err(wrong)? {
                    let known = proposals.iter().position(|known| *known.proposal_reference_ref() == reference);
                    proposals.remove(known.ok_or_else(|| wrong("an unknown proposal was taken back"))?);
                }
            }
            _ => return Err(wrong("proposals of an unknown kind")),
        }
        // Nobody can commit to their own removal.
        let own = state.group.own_leaf_index();
        let removed =
            |one: &QueuedProposal| matches!(one.proposal(), Proposal::Remove(remove) if remove.removed() == own);
        if proposals.is_empty() || proposals.iter().any(removed) {
            self.proposals = proposals;
            return Ok(None);
        }

        let mut next = state.with_proposals(&proposals)?;
        let commit = next
            .group
            .commit_builder()
            .consume_proposal_store(true)
            .leaf_node_lifetime_policy(LeafNodeLifetimePolicy::Skip)
            .load_psks(&next.vault.storage)
            .map_err(wrong)?
            .build(&next.vault.crypto, &next.vault.crypto, &self.signer, |_| true)
            .map_err(wrong)?
            .stage_commit(&next.vault)
            .map_err(wrong)?;
        let mut message = commit.commit().tls_serialize_detached().map_err(wrong)?;
        let own = message.clone();
        if let Some(welcome) = commit.welcome() {
            welcome.tls_serialize(&mut message).map_err(wrong)?;
        }
        if self.commits.len() >= MOST_COMMITS {
            self.commits.remove(0);
        }
        self.commits.push((own, next));
        self.proposals = proposals;
        Ok(Some(message))
    }

    /// Only Discord may propose, and only to add people who are in the call or to remove somebody.
    fn check_proposal(&self, state: &mut State, message: MlsMessageIn) -> Result<QueuedProposal, GroupError> {
        let message = message.try_into_protocol_message().map_err(wrong)?;
        if message.wire_format() != WireFormat::PublicMessage {
            return Err(wrong("a proposal is encrypted"));
        }
        let processed = state
            .group
            .process_message_with_lifetime_policy(&state.vault, message, LeafNodeLifetimePolicy::Skip)
            .map_err(wrong)?;
        let ProcessedMessageContent::ProposalMessage(proposal) = processed.into_content() else {
            return Err(wrong("something else came as a proposal"));
        };
        if !matches!(proposal.sender(), Sender::External(_)) {
            return Err(wrong("a proposal does not come from Discord"));
        }
        match proposal.proposal() {
            Proposal::Add(add) => self.check_present(add.key_package().leaf_node().credential())?,
            Proposal::Remove(_) => {}
            _ => return Err(wrong("a proposal does more than add or remove")),
        }
        Ok(*proposal)
    }

    fn check_present(&self, credential: &Credential) -> Result<(), GroupError> {
        let user = user_of(credential)?;
        if self.present.contains(&user) { Ok(()) } else { Err(wrong("somebody who is not in the call was added")) }
    }

    /// Moves on to the next epoch with the commit that Discord picked.
    pub fn commit(&mut self, bytes: &[u8]) -> Result<Committed, GroupError> {
        let Some(state) = &self.state else { return Ok(Committed::Ignored) };
        let next = if let Some(index) = self.commits.iter().position(|(own, _)| own == bytes) {
            let (_, mut next) = self.commits.swap_remove(index);
            next.group.merge_pending_commit(&next.vault).map_err(wrong)?;
            next
        } else if !self.established && self.proposals.is_empty() {
            return Ok(Committed::Ignored);
        } else if self.established {
            let mut next = state.with_proposals(&self.proposals)?;
            let staged = self.check_commit(&mut next, bytes)?;
            next.group.merge_staged_commit(&next.vault, staged).map_err(wrong)?;
            next
        } else {
            return Err(wrong("a commit of somebody else for a group that does not exist yet"));
        };
        if next.group.is_active() {
            next.members()?;
        }
        self.enter(next);
        Ok(Committed::NewEpoch)
    }

    fn check_commit(&self, state: &mut State, bytes: &[u8]) -> Result<StagedCommit, GroupError> {
        let message = MlsMessageIn::tls_deserialize_exact(bytes).map_err(wrong)?;
        let message = message.try_into_protocol_message().map_err(wrong)?;
        if message.wire_format() != WireFormat::PublicMessage {
            return Err(wrong("a commit is encrypted"));
        }
        let processed = state
            .group
            .process_message_with_lifetime_policy(&state.vault, message, LeafNodeLifetimePolicy::Skip)
            .map_err(wrong)?;
        let (sender, credential) = (processed.sender().clone(), processed.credential().clone());
        let ProcessedMessageContent::StagedCommitMessage(staged) = processed.into_content() else {
            return Err(wrong("something else came as a commit"));
        };
        if !matches!(sender, Sender::Member(_)) {
            return Err(wrong("a commit does not come from a member"));
        }
        if staged.update_path_leaf_node().is_some_and(|leaf| *leaf.credential() != credential) {
            return Err(wrong("a commit changes who somebody is"));
        }
        let committed: Vec<_> = staged.queued_proposals().collect();
        let by_reference = committed.iter().all(|one| one.proposal_or_ref_type() == ProposalOrRefType::Reference);
        let known = committed.iter().all(|one| self.proposals.iter().any(|known| same(known, one)));
        if !by_reference || !known || committed.len() != self.proposals.len() {
            return Err(wrong("a commit does not match the proposals"));
        }
        Ok(*staged)
    }

    /// Joins the group with an invitation to the last key package.
    pub fn welcome(&mut self, bytes: &[u8]) -> Result<(), GroupError> {
        if self.established {
            return Err(wrong("an invitation to a group that this client is in"));
        }
        let vault = self.joining.clone().ok_or_else(|| wrong("an invitation without a key package"))?;
        let external = self.external.as_ref().ok_or_else(|| wrong("an invitation without an external sender"))?;
        let welcome = Welcome::tls_deserialize_exact(bytes).map_err(wrong)?;
        let config = MlsGroupJoinConfig::builder()
            .wire_format_policy(PURE_PLAINTEXT_WIRE_FORMAT_POLICY)
            .use_ratchet_tree_extension(true)
            .build();
        let staged = StagedWelcome::build_from_welcome(&vault, &config, welcome)
            .map_err(wrong)?
            .leaf_node_lifetime_policy(LeafNodeLifetimePolicy::Skip)
            .build()
            .map_err(wrong)?;
        let group = staged.into_group(&vault).map_err(wrong)?;
        let next = State { vault, group };

        if *next.group.group_id() != self.id || next.group.ciphersuite() != SUITE {
            return Err(wrong("an invitation to another group"));
        }
        if next.group.extensions().external_senders().map(Vec::as_slice) != Some(std::slice::from_ref(external)) {
            return Err(wrong("somebody other than Discord could change the group"));
        }
        next.group.members().try_for_each(|member| self.check_present(&member.credential))?;
        next.members()?;
        self.enter(next);
        Ok(())
    }

    fn enter(&mut self, state: State) {
        self.clear();
        self.joining = None;
        // Whoever was removed has no more keys and waits to be added again.
        self.established = state.group.is_active();
        self.state = self.established.then_some(state);
    }

    /// The secret that each member's frames are encrypted with in this epoch.
    pub fn secrets(&self) -> Result<Vec<(UserId, Vec<u8>)>, GroupError> {
        let Some(state) = self.state.as_ref().filter(|_| self.established) else { return Ok(Vec::new()) };
        let secret = |user: UserId| {
            let secret = state.group.export_secret(&state.vault.crypto, LABEL, &user.get().to_le_bytes(), 16);
            Ok((user, secret.map_err(wrong)?.as_slice().to_vec()))
        };
        state.members()?.into_iter().map(secret).collect()
    }

    /// Thirty digits that are the same for everybody in the group, if nobody is in between.
    pub fn code(&self) -> Option<String> {
        let state = self.state.as_ref().filter(|_| self.established)?;
        let groups = state.group.epoch_authenticator().as_slice().as_chunks::<5>().0.iter().take(6);
        let digits = groups.map(|group| group.iter().fold(0, |number, &byte| number << 8 | u64::from(byte)) % 100_000);
        Some(digits.map(|digits| format!("{digits:05}")).collect::<Vec<_>>().join(" "))
    }
}

fn same(one: &QueuedProposal, other: &QueuedProposal) -> bool {
    one.proposal_reference_ref() == other.proposal_reference_ref()
}

/// A stand-in for Discord.
#[cfg(test)]
pub(super) mod testing {
    use super::*;

    /// The voice gateway's part of the protocol.
    pub struct Discord {
        pub signer: SignatureKeyPair,
        pub epoch: u64,
    }

    impl Discord {
        pub const CHANNEL: u64 = 99;

        pub fn new() -> Self {
            Self { signer: SignatureKeyPair::new(SUITE.signature_algorithm()).unwrap(), epoch: 0 }
        }

        pub fn external_sender(&self) -> Vec<u8> {
            let credential = BasicCredential::new(b"discord".to_vec());
            ExternalSender::new(self.signer.public().into(), credential.into()).tls_serialize_detached().unwrap()
        }

        pub fn add(&self, package: &[u8]) -> MlsMessageOut {
            let package = KeyPackageIn::tls_deserialize_exact(package).unwrap();
            let package = package.validate(&RustCrypto::default(), ProtocolVersion::Mls10).unwrap();
            let (id, index) = (GroupId::from_slice(&Self::CHANNEL.to_be_bytes()), SenderExtensionIndex::new(0));
            ExternalProposal::new_add::<Vault>(package, id, self.epoch.into(), &self.signer, index).unwrap()
        }

        pub fn remove(&self, leaf: u32) -> MlsMessageOut {
            let (id, index) = (GroupId::from_slice(&Self::CHANNEL.to_be_bytes()), SenderExtensionIndex::new(0));
            let leaf = LeafNodeIndex::new(leaf);
            ExternalProposal::new_remove::<Vault>(leaf, id, self.epoch.into(), &self.signer, index).unwrap()
        }
    }

    pub fn append(proposals: Vec<MlsMessageOut>) -> Vec<u8> {
        [vec![0], proposals.tls_serialize_detached().unwrap()].concat()
    }

    /// Commit and invitation.
    pub fn split(message: &[u8]) -> (Vec<u8>, Vec<u8>) {
        let mut rest = message;
        MlsMessageIn::tls_deserialize(&mut rest).unwrap();
        (message[..message.len() - rest.len()].to_vec(), rest.to_vec())
    }
}

#[cfg(test)]
mod tests {
    use super::testing::{Discord, append, split};
    use super::*;

    fn member(discord: &Discord, user: u64, others: &[u64]) -> (Group, Vec<u8>) {
        let mut group = Group::new(Discord::CHANNEL.into(), user.into()).unwrap();
        others.iter().for_each(|&other| group.joined(other.into()));
        group.set_external_sender(&discord.external_sender()).unwrap();
        let package = group.reset().unwrap();
        (group, package)
    }

    fn assert_agree(groups: &[&Group], users: &[u64]) {
        let secrets = groups[0].secrets().unwrap();
        assert_eq!(secrets.iter().map(|(user, _)| user.get()).collect::<Vec<_>>(), users);
        for group in groups {
            assert_eq!(group.secrets().unwrap(), secrets);
            assert_eq!(group.code(), groups[0].code());
        }
        assert_eq!(groups[0].code().unwrap().len(), 35);
    }

    /// Two members, where the commit of the first was picked.
    fn pair(discord: &mut Discord, others: &[u64]) -> (Group, Group) {
        let (mut one, _) = member(discord, 1, &[&[2], others].concat());
        let (mut two, package) = member(discord, 2, &[&[1], others].concat());
        assert!(one.code().is_none() && one.secrets().unwrap().is_empty());
        let message = one.propose(&append(vec![discord.add(&package)])).unwrap().unwrap();
        let (commit, welcome) = split(&message);
        assert_eq!(one.commit(&commit).unwrap(), Committed::NewEpoch);
        two.welcome(&welcome).unwrap();
        discord.epoch = 1;
        assert_agree(&[&one, &two], &[1, 2]);
        (one, two)
    }

    #[test]
    fn members_join_and_leave() {
        let mut discord = Discord::new();
        let (mut one, mut two) = pair(&mut discord, &[]);
        let before = one.secrets().unwrap();

        one.joined(3.into());
        two.joined(3.into());
        let (mut three, package) = member(&discord, 3, &[1, 2]);
        let proposals = append(vec![discord.add(&package)]);
        one.propose(&proposals).unwrap().unwrap();
        let (commit, welcome) = split(&two.propose(&proposals).unwrap().unwrap());
        one.commit(&commit).unwrap();
        two.commit(&commit).unwrap();
        three.welcome(&welcome).unwrap();
        discord.epoch = 2;
        assert_agree(&[&one, &two, &three], &[1, 2, 3]);
        assert_ne!(one.secrets().unwrap()[0], before[0]);

        let proposals = append(vec![discord.remove(0)]);
        let (commit, welcome) = split(&three.propose(&proposals).unwrap().unwrap());
        assert!(welcome.is_empty());
        two.propose(&proposals).unwrap().unwrap();
        assert!(one.propose(&proposals).unwrap().is_none());
        two.commit(&commit).unwrap();
        three.commit(&commit).unwrap();
        assert_agree(&[&two, &three], &[2, 3]);
        one.commit(&commit).unwrap();
        assert!(one.secrets().unwrap().is_empty() && one.code().is_none());
    }

    #[test]
    fn an_earlier_commit_may_be_picked() {
        let discord = Discord::new();
        let (mut one, _) = member(&discord, 1, &[2, 3]);
        let (mut two, second) = member(&discord, 2, &[1, 3]);
        let (_, third) = member(&discord, 3, &[1, 2]);
        let (commit, welcome) = split(&one.propose(&append(vec![discord.add(&second)])).unwrap().unwrap());
        one.propose(&append(vec![discord.add(&third)])).unwrap().unwrap();
        one.commit(&commit).unwrap();
        two.welcome(&welcome).unwrap();
        assert_agree(&[&one, &two], &[1, 2]);
    }

    #[test]
    fn proposals_can_be_taken_back() {
        let discord = Discord::new();
        let (mut one, _) = member(&discord, 1, &[2, 3]);
        let (_, second) = member(&discord, 2, &[1, 3]);
        let (mut three, third) = member(&discord, 3, &[1, 2]);
        one.propose(&append(vec![discord.add(&second), discord.add(&third)])).unwrap().unwrap();
        let reference = one.proposals[0].proposal_reference_ref().clone();
        let revoke = [vec![1], vec![reference].tls_serialize_detached().unwrap()].concat();
        let (commit, welcome) = split(&one.propose(&revoke).unwrap().unwrap());
        assert!(one.propose(&revoke).is_err());
        one.commit(&commit).unwrap();
        three.welcome(&welcome).unwrap();
        assert_agree(&[&one, &three], &[1, 3]);
    }

    #[test]
    fn strangers_are_kept_out() {
        let mut discord = Discord::new();
        let (mut one, mut two) = pair(&mut discord, &[]);

        // Not in the call.
        let (mut three, package) = member(&discord, 3, &[1]);
        let proposals = append(vec![discord.add(&package)]);
        assert!(one.propose(&proposals).is_err());
        assert!(one.proposals.is_empty());

        // Proposed by somebody who only claims to be Discord.
        let other = Discord { epoch: 1, ..Discord::new() };
        one.joined(3.into());
        assert!(one.propose(&append(vec![other.add(&package)])).is_err());

        // Invited to a group with a member who is not in the call.
        two.joined(3.into());
        let (commit, welcome) = split(&two.propose(&proposals).unwrap().unwrap());
        assert!(three.welcome(&welcome).is_err());
        assert!(three.secrets().unwrap().is_empty());

        // The commit does not match what Discord proposed to this client.
        assert!(one.commit(&commit).is_err());
        one.propose(&proposals).unwrap();
        one.commit(&commit).unwrap();
    }

    #[test]
    fn a_group_with_another_external_sender_is_refused() {
        let mut other = Discord::new();
        let (mut one, _) = pair(&mut other, &[3]);
        let (mut three, package) = member(&Discord::new(), 3, &[1, 2]);
        let (_, welcome) = split(&one.propose(&append(vec![other.add(&package)])).unwrap().unwrap());
        let error = three.welcome(&welcome).unwrap_err();
        assert_eq!(error.to_string(), "somebody other than Discord could change the group");
    }

    #[test]
    fn a_member_recovers_from_an_invalid_commit() {
        let mut discord = Discord::new();
        let (mut one, mut two) = pair(&mut discord, &[]);
        assert!(one.commit(b"nonsense").is_err());
        assert!(one.propose(b"\x07nonsense").is_err());
        assert_agree(&[&one, &two], &[1, 2]);

        // It resets itself, Discord removes it, and adds it again with the new key package.
        let package = one.reset().unwrap();
        assert!(one.secrets().unwrap().is_empty());
        let proposals = append(vec![discord.remove(0), discord.add(&package)]);
        assert!(one.propose(&proposals).is_err());
        let (commit, welcome) = split(&two.propose(&proposals).unwrap().unwrap());
        two.commit(&commit).unwrap();
        one.welcome(&welcome).unwrap();
        assert_agree(&[&one, &two], &[1, 2]);
    }
}
