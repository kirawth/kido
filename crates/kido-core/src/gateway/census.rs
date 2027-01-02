//! Counts the guilds of a shard, for the numbers of the whole bot.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::model::GuildId;
use crate::model::event::EventKind;

/// Guilds and members of a shard. It goes along with the session when another process takes over.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Count {
    pub guilds: u32,
    pub members: u64,
}

#[derive(Default)]
pub(super) struct Census {
    pub count: Count,
    /// Members of each guild, zero until they come. Those from before a handover are not in here.
    known: HashMap<GuildId, u32>,
}

#[derive(Deserialize)]
struct Ready {
    guilds: Vec<Guild>,
}

#[derive(Deserialize)]
struct Guild {
    id: GuildId,
    #[serde(default)]
    member_count: u32,
    #[serde(default)]
    unavailable: bool,
}

impl Census {
    pub fn continue_from(&mut self, count: Count) {
        *self = Self { count, known: HashMap::new() };
    }

    /// Takes part of an event. One that cannot be read is logged elsewhere.
    pub fn read(&mut self, kind: EventKind, data: &str) -> Option<()> {
        match kind {
            EventKind::Ready => {
                let ready: Ready = serde_json::from_str(data).ok()?;
                self.known = ready.guilds.iter().map(|guild| (guild.id, 0)).collect();
                self.count = Count { guilds: self.known.len() as u32, members: 0 };
            }
            EventKind::GuildCreate => {
                let guild: Guild = serde_json::from_str(data).ok().filter(|guild: &Guild| !guild.unavailable)?;
                match self.known.insert(guild.id, guild.member_count) {
                    Some(before) => self.leave(before),
                    None => self.count.guilds += 1,
                }
                self.count.members += u64::from(guild.member_count);
            }
            EventKind::GuildDelete => {
                let guild: Guild = serde_json::from_str(data).ok()?;
                let average = (self.count.members / u64::from(self.count.guilds.max(1))) as u32;
                if guild.unavailable {
                    // It comes back with a `GUILD_CREATE`, which must not count again.
                    self.known.entry(guild.id).or_insert(average);
                } else {
                    let members = self.known.remove(&guild.id).unwrap_or(average);
                    self.leave(members);
                    self.count.guilds = self.count.guilds.saturating_sub(1);
                }
            }
            _ => {}
        }
        Some(())
    }

    fn leave(&mut self, members: u32) {
        self.count.members = self.count.members.saturating_sub(members.into());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_every_guild_once() {
        let mut census = Census::default();
        let mut read = |kind, data: &str| {
            census.read(kind, data);
            (census.count.guilds, census.count.members)
        };
        use EventKind::{GuildCreate, GuildDelete, Ready};
        assert_eq!(read(Ready, r#"{"guilds":[{"id":"1","unavailable":true},{"id":"2","unavailable":true}]}"#), (2, 0));
        assert_eq!(read(GuildCreate, r#"{"id":"1","member_count":10}"#), (2, 10));
        assert_eq!(read(GuildCreate, r#"{"id":"2","member_count":30,"unavailable":false}"#), (2, 40));
        assert_eq!(read(GuildCreate, r#"{"id":"3","member_count":5}"#), (3, 45));
        assert_eq!(read(GuildDelete, r#"{"id":"2","unavailable":true}"#), (3, 45));
        assert_eq!(read(GuildCreate, r#"{"id":"2","member_count":31}"#), (3, 46));
        assert_eq!(read(GuildDelete, r#"{"id":"1"}"#), (2, 36));

        // The next process knows only the sum.
        census.continue_from(Count { guilds: 4, members: 400 });
        let mut read = |kind, data: &str| {
            census.read(kind, data);
            (census.count.guilds, census.count.members)
        };
        assert_eq!(read(GuildDelete, r#"{"id":"2","unavailable":true}"#), (4, 400));
        assert_eq!(read(GuildCreate, r#"{"id":"2","member_count":90}"#), (4, 390));
        assert_eq!(read(GuildCreate, r#"{"id":"9","member_count":10}"#), (5, 400));
        assert_eq!(read(GuildDelete, r#"{"id":"7"}"#), (4, 320));
    }
}
