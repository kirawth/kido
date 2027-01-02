//! Who did it: joins an event with its entry in the audit log.

use std::collections::{HashMap, VecDeque};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use tokio::sync::Notify;
use tokio::time::{Instant, timeout_at};

use super::Client;
use crate::handler::State;
use crate::model::event::*;
use crate::model::query::ListGuildAuditLogEntriesQuery;
use crate::model::*;

/// How long the entry may come before or after the event.
const BEFORE: Duration = Duration::from_secs(10);
const AFTER: Duration = Duration::from_secs(3);

/// What to look for in the audit log.
#[derive(Clone, Debug)]
pub struct Sought {
    guild: GuildId,
    actions: &'static [AuditLogEvent],
    /// What it was done to. `None` if the event does not say.
    target: Option<u64>,
    /// The message that was deleted and where. Discord counts those in one entry for some minutes.
    message: Option<(ChannelId, MessageId)>,
}

/// An event that the audit log may have an entry for, for
/// [`ClientBuilder::event_with_actor`](super::ClientBuilder::event_with_actor).
pub trait Audited: Event {
    /// What to look for. `None` outside guilds.
    #[doc(hidden)]
    fn sought(&self) -> Option<Sought>;
}

macro_rules! audited {
    ($($event:ident: $($action:ident)|+, |$value:ident| $guild:expr, $target:expr;)*) => {$(
        impl Audited for $event {
            fn sought(&self) -> Option<Sought> {
                let $value = self;
                Some(Sought {
                    guild: $guild,
                    actions: &[$(AuditLogEvent::$action),+],
                    target: Some($target.get()),
                    message: None,
                })
            }
        }
    )*};
}

audited! {
    GuildUpdate: GuildUpdate, |guild| guild.id, guild.id;
    GuildBanAdd: MemberBanAdd, |event| event.guild_id, event.user.id;
    GuildBanRemove: MemberBanRemove, |event| event.guild_id, event.user.id;
    GuildMemberAdd: BotAdd, |member| member.guild_id?, member.user.as_ref()?.id;
    GuildMemberRemove: MemberKick | MemberPrune, |event| event.guild_id, event.user.id;
    GuildMemberUpdate: MemberUpdate | MemberRoleUpdate, |member| member.guild_id?, member.user.as_ref()?.id;
    GuildRoleCreate: RoleCreate, |event| event.guild_id, event.role.id;
    GuildRoleUpdate: RoleUpdate, |event| event.guild_id, event.role.id;
    GuildRoleDelete: RoleDelete, |event| event.guild_id, event.role_id;
    ChannelCreate: ChannelCreate, |channel| channel.guild_id?, channel.id;
    ChannelUpdate: ChannelUpdate | ChannelOverwriteCreate | ChannelOverwriteUpdate | ChannelOverwriteDelete,
        |channel| channel.guild_id?, channel.id;
    ChannelDelete: ChannelDelete, |channel| channel.guild_id?, channel.id;
    ThreadCreate: ThreadCreate, |channel| channel.guild_id?, channel.id;
    ThreadUpdate: ThreadUpdate, |channel| channel.guild_id?, channel.id;
    ThreadDelete: ThreadDelete, |channel| channel.guild_id?, channel.id;
    MessageDeleteBulk: MessageBulkDelete, |event| event.guild_id?, event.channel_id;
}

impl Audited for MessageDelete {
    fn sought(&self) -> Option<Sought> {
        let (guild, message) = (self.guild_id?, Some((self.channel_id, self.id)));
        Some(Sought { guild, actions: &[AuditLogEvent::MessageDelete], target: None, message })
    }
}

impl Sought {
    fn fits(&self, entry: &AuditLogEntry) -> bool {
        let channel = || entry.options.get("channel_id").and_then(|id| id.parse().ok());
        // A prune names nobody.
        let anyone = entry.action_type == AuditLogEvent::MemberPrune;
        self.actions.contains(&entry.action_type)
            && (anyone || self.target.is_none_or(|target| entry.target_id.is_some_and(|id| id.get() == target)))
            && self.message.is_none_or(|(sought, _)| channel() == Some(sought))
    }
}

/// How many messages an entry stands for.
fn count(entry: &AuditLogEntry) -> u64 {
    entry.options.get("count").and_then(|count| count.parse().ok()).unwrap_or(1)
}

struct Recent {
    at: Instant,
    guild: GuildId,
    entry: AuditLogEntry,
    /// The deleted message that this one is for, once it is known.
    message: Option<MessageId>,
}

/// Entries of the audit log that just came.
#[derive(Default)]
pub(crate) struct Trail {
    recent: Mutex<VecDeque<Recent>>,
    /// The last known numbers of deleted messages, by entry.
    counts: Mutex<HashMap<AuditLogEntryId, u64>>,
    arrived: Notify,
}

impl Trail {
    fn recent(&self) -> MutexGuard<'_, VecDeque<Recent>> {
        self.recent.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn add(&self, entry: &AuditLogEntry) {
        let Some(guild) = entry.guild_id else { return };
        self.notes(entry);
        self.push(guild, entry.clone(), None);
        self.arrived.notify_waiters();
    }

    fn push(&self, guild: GuildId, entry: AuditLogEntry, message: Option<MessageId>) {
        let at = Instant::now();
        let mut recent = self.recent();
        while recent.front().is_some_and(|old| at.duration_since(old.at) > BEFORE) {
            recent.pop_front();
        }
        recent.push_back(Recent { at, guild, entry, message });
    }

    /// Remembers the count of an entry. Returns whether it went up.
    fn notes(&self, entry: &AuditLogEntry) -> bool {
        if entry.action_type != AuditLogEvent::MessageDelete {
            return true;
        }
        let mut counts = self.counts.lock().unwrap_or_else(PoisonError::into_inner);
        if counts.len() == counts.capacity() {
            let old = Timestamp::now().as_secs() - 60 * 60;
            counts.retain(|id, _| id.created_at().as_secs() > old);
        }
        let new = count(entry);
        counts.insert(entry.id, new).is_some_and(|before| new > before)
    }

    fn find(&self, sought: &Sought) -> Option<AuditLogEntry> {
        let now = Instant::now();
        let message = sought.message.map(|(_, id)| id);
        let mut recent = self.recent();
        let fits = |one: &&mut Recent| {
            one.guild == sought.guild
                && now.duration_since(one.at) <= BEFORE
                && (one.message.is_none() || one.message == message)
                && sought.fits(&one.entry)
        };
        let found = recent.iter_mut().rev().find(fits)?;
        // The next message needs an entry of its own.
        found.message = message;
        Some(found.entry.clone())
    }
}

impl<S: State> Client<S> {
    /// Waits for the entry that belongs to an event.
    pub(super) async fn actor_of(&self, sought: Sought) -> Option<AuditLogEntry> {
        let trail = &self.shared().trail;
        let until = Instant::now() + AFTER;
        loop {
            let arrived = trail.arrived.notified();
            tokio::pin!(arrived);
            // From here on, nothing that comes is missed.
            arrived.as_mut().enable();
            if let Some(entry) = trail.find(&sought) {
                return Some(entry);
            }
            if timeout_at(until, arrived).await.is_err() {
                break;
            }
        }
        // Another message deleted by the same person only changes the count of the entry, and no event tells.
        let (_, message) = sought.message?;
        let query = ListGuildAuditLogEntriesQuery::new().action_type(AuditLogEvent::MessageDelete).limit(10_u32);
        let log = self.http().list_guild_audit_log_entries(sought.guild).query(query).await;
        let entries = log.inspect_err(|error| tracing::debug!(%error, "could not read the audit log")).ok()?;
        let higher = entries.audit_log_entries.into_iter().filter(|entry| trail.notes(entry));
        for entry in higher.filter(|entry| sought.fits(entry)) {
            trail.push(sought.guild, entry, Some(message));
        }
        // Another handler of the same event may have looked first.
        trail.find(&sought)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn entries_are_found_by_what_they_say() {
        let trail = Trail::default();
        let entry = |id: u64, action: u32, target: &str, options: serde_json::Value| -> AuditLogEntry {
            serde_json::from_value(json!({
                "id": id.to_string(), "action_type": action, "target_id": target, "guild_id": "1", "user_id": "9",
                "options": options,
            }))
            .unwrap()
        };
        trail.add(&entry(1, 22, "5", json!({})));
        trail.add(&entry(2, 72, "5", json!({ "channel_id": "7", "count": "1" })));
        let ban = |guild: &str, user: &str| {
            let event = json!({ "guild_id": guild, "user": { "id": user } });
            serde_json::from_value::<GuildBanAdd>(event).unwrap().sought().unwrap()
        };
        assert_eq!(trail.find(&ban("1", "5")).unwrap().id.get(), 1);
        assert!(trail.find(&ban("1", "6")).is_none());
        assert!(trail.find(&ban("2", "5")).is_none());
        let deleted = |channel: &str, id: &str| {
            let event = json!({ "guild_id": "1", "channel_id": channel, "id": id });
            serde_json::from_value::<MessageDelete>(event).unwrap().sought().unwrap()
        };
        assert_eq!(trail.find(&deleted("7", "1")).unwrap().id.get(), 2);
        assert_eq!(trail.find(&deleted("7", "1")).unwrap().id.get(), 2);
        assert!(trail.find(&deleted("7", "2")).is_none());
        assert!(trail.find(&deleted("8", "1")).is_none());
        assert!(!trail.notes(&entry(2, 72, "5", json!({ "count": "1" }))));
        assert!(trail.notes(&entry(2, 72, "5", json!({ "count": "2" }))));
    }
}
