//! Made-up events in the shape that Discord sends them. The seed is fixed, so every run and every
//! library gets the same bytes.

use fastrand::Rng;
use serde_json::{Value, json};

pub const APPLICATION_ID: u64 = 1_100_000_000_000_000_001;
const FIRST_ID: u64 = 1_200_000_000_000_000_000;
const WORDS: &[&str] = &[
    "the",
    "a",
    "server",
    "does",
    "anyone",
    "know",
    "why",
    "this",
    "works",
    "on",
    "my",
    "machine",
    "but",
    "not",
    "there",
    "thanks",
    "again",
    "see",
    "you",
    "tomorrow",
    "great",
    "idea",
    "please",
    "check",
    "<@1200000000000004096>",
    "déjà",
    "🎉",
    "https://example.com/some/page?with=query",
    "\"quoted\"",
    "new\nline",
];

/// How many of 1,000 events are of each kind. This is an estimate for a bot in public communities with
/// all intents, where presences and typing are most of the traffic.
const MIX: &[(&str, u32)] = &[
    ("PRESENCE_UPDATE", 380),
    ("MESSAGE_CREATE", 200),
    ("TYPING_START", 150),
    ("GUILD_MEMBER_UPDATE", 60),
    ("MESSAGE_REACTION_ADD", 60),
    ("VOICE_STATE_UPDATE", 50),
    ("MESSAGE_UPDATE", 30),
    ("MESSAGE_DELETE", 20),
    ("GUILD_MEMBER_ADD", 15),
    ("GUILD_MEMBER_REMOVE", 15),
    ("MESSAGE_REACTION_REMOVE", 10),
    ("CHANNEL_UPDATE", 5),
    ("GUILD_ROLE_UPDATE", 5),
];

pub struct Data {
    rng: Rng,
    next_id: u64,
}

impl Data {
    pub fn new() -> Self {
        Self { rng: Rng::with_seed(7), next_id: FIRST_ID + (1 << 40) }
    }

    /// Events in the given mix, and how many of them are messages.
    pub fn events(&mut self, count: usize) -> (Vec<(&'static str, Value)>, usize) {
        let total: u32 = MIX.iter().map(|(_, share)| share).sum();
        let mut events = Vec::with_capacity(count);
        for _ in 1..count {
            let mut number = self.rng.u32(..total);
            let (kind, _) = MIX
                .iter()
                .find(|(_, share)| {
                    let found = number < *share;
                    number = number.wrapping_sub(*share);
                    found
                })
                .unwrap();
            let event = self.event(kind);
            events.push((*kind, event));
        }
        // The last one has to be handled in every case, so that the time until the end is comparable.
        let last = self.event("MESSAGE_CREATE");
        events.push(("MESSAGE_CREATE", last));
        let messages = events.iter().filter(|(kind, _)| *kind == "MESSAGE_CREATE").count();
        (events, messages)
    }

    pub fn event(&mut self, kind: &str) -> Value {
        let (guild, channel, user) = (self.old(1000), self.old(40_000), self.user());
        let member = self.member();
        match kind {
            "PRESENCE_UPDATE" => {
                let activities = match self.rng.u8(..3) {
                    0 => json!([]),
                    1 => {
                        json!([{ "type": 4, "state": self.words(1, 6), "name": "Custom Status", "id": "custom", "created_at": 1_766_800_000_123u64 }])
                    }
                    _ => json!([{
                        "type": 0, "name": self.words(1, 3), "id": self.hash()["a_".len()..16], "created_at": 1_766_800_000_123u64,
                        "timestamps": { "start": 1_766_790_000_000u64 }, "state": self.words(1, 5), "details": self.words(1, 5),
                        "application_id": self.old(500), "assets": { "large_image": self.id(), "large_text": self.words(1, 3) },
                    }]),
                };
                let status = *self.rng.choice(&["online", "idle", "dnd", "offline"]).unwrap();
                json!({ "user": { "id": user["id"] }, "status": status, "guild_id": guild, "client_status": { "desktop": status }, "activities": activities })
            }
            "TYPING_START" => {
                let mut member = member;
                let id = user["id"].clone();
                member["user"] = user;
                json!({ "user_id": id, "timestamp": 1_766_800_000, "member": member, "channel_id": channel, "guild_id": guild })
            }
            "MESSAGE_CREATE" | "MESSAGE_UPDATE" => self.message(guild, channel, user, member),
            "MESSAGE_DELETE" => json!({ "id": self.id(), "channel_id": channel, "guild_id": guild }),
            "MESSAGE_REACTION_ADD" => {
                let id = user["id"].clone();
                let mut member = member;
                member["user"] = user;
                json!({
                    "user_id": id, "type": 0, "message_id": self.id(), "message_author_id": self.old(80_000), "member": member,
                    "emoji": { "name": "👍", "id": null }, "channel_id": channel, "burst": false, "guild_id": guild, "burst_colors": [],
                })
            }
            "MESSAGE_REACTION_REMOVE" => json!({
                "user_id": user["id"], "type": 0, "message_id": self.id(), "emoji": { "name": "wave", "id": self.id() },
                "channel_id": channel, "burst": false, "guild_id": guild,
            }),
            "GUILD_MEMBER_ADD" | "GUILD_MEMBER_UPDATE" => {
                let mut member = member;
                member["user"] = user;
                member["guild_id"] = guild.into();
                member
            }
            "GUILD_MEMBER_REMOVE" => json!({ "user": user, "guild_id": guild }),
            "VOICE_STATE_UPDATE" => {
                let id = user["id"].clone();
                let mut member = member;
                member["user"] = user;
                json!({
                    "member": member, "user_id": id, "suppress": false, "session_id": "30f32c5d54ae86130fc4a215c7474263", "self_video": false,
                    "self_mute": self.rng.bool(), "self_deaf": false, "request_to_speak_timestamp": null, "mute": false, "guild_id": guild,
                    "deaf": false, "channel_id": channel,
                })
            }
            "CHANNEL_UPDATE" => {
                let mut channel = self.channel(3);
                channel["guild_id"] = guild.into();
                channel
            }
            "GUILD_ROLE_UPDATE" => json!({ "role": self.role(3), "guild_id": guild }),
            _ => unreachable!("{kind} is not in the mix"),
        }
    }

    fn message(&mut self, guild: String, channel: String, author: Value, member: Value) -> Value {
        let embeds = if self.rng.u8(..10) == 0 {
            json!([{
                "type": "rich", "title": self.words(2, 6), "description": self.words(10, 60), "color": 7_102_400, "url": "https://example.com/",
                "content_scan_version": 0, "footer": { "text": self.words(1, 4) },
                "fields": [{ "name": self.words(1, 3), "value": self.words(1, 9), "inline": true }, { "name": self.words(1, 3), "value": self.words(1, 9), "inline": false }],
            }])
        } else {
            json!([])
        };
        let attachments = if self.rng.u8(..10) == 0 {
            json!([{
                "id": self.id(), "filename": "image.png", "size": 183_224, "width": 1200, "height": 800, "content_type": "image/png",
                "url": "https://cdn.discordapp.com/attachments/1200000000000000000/1200000000000000001/image.png?ex=6&is=5&hm=4",
                "proxy_url": "https://media.discordapp.net/attachments/1200000000000000000/1200000000000000001/image.png?ex=6&is=5&hm=4",
                "placeholder": "3PcFBYBYeHiIh3iAeIeHd3Z3BQAAAAAA", "placeholder_version": 1, "content_scan_version": 0,
            }])
        } else {
            json!([])
        };
        let mentions = if self.rng.u8(..5) == 0 {
            let mut user = self.user();
            user["member"] = self.member();
            json!([user])
        } else {
            json!([])
        };
        json!({
            "type": 0, "tts": false, "timestamp": "2026-12-22T17:21:09.412000+00:00", "pinned": false, "nonce": self.id(), "mentions": mentions,
            "mention_roles": [], "mention_everyone": false, "member": member, "id": self.id(), "flags": 0, "embeds": embeds,
            "edited_timestamp": null, "content": self.words(1, 40), "components": [], "channel_type": 0, "channel_id": channel, "author": author,
            "attachments": attachments, "guild_id": guild,
        })
    }

    /// A guild as it arrives when the bot starts.
    pub fn guild(&mut self, index: u64) -> Value {
        let id = (FIRST_ID + (index << 22)).to_string();
        let members: Vec<Value> = {
            // Everyone is in a guild once, but can be in several guilds.
            let first = self.rng.u64(..79_900);
            (0..100)
                .map(|offset| {
                    let mut member = self.member();
                    member["user"] = user(first + offset);
                    member
                })
                .collect()
        };
        json!({
            "id": id, "name": self.words(1, 4), "icon": self.hash(), "description": null, "home_header": null, "splash": null, "discovery_splash": null,
            "features": ["COMMUNITY", "NEWS", "ANIMATED_ICON", "INVITE_SPLASH"], "banner": null, "owner_id": members[0]["user"]["id"],
            "application_id": null, "region": "deprecated", "afk_channel_id": null, "afk_timeout": 300, "system_channel_id": self.id(),
            "system_channel_flags": 0, "widget_enabled": false, "widget_channel_id": null, "verification_level": 1,
            "default_message_notifications": 1, "mfa_level": 0, "explicit_content_filter": 2, "max_presences": null, "max_members": 500_000,
            "max_stage_video_channel_users": 50, "max_video_channel_users": 25, "vanity_url_code": null, "premium_tier": 1,
            "premium_subscription_count": 4, "preferred_locale": "en-US", "rules_channel_id": self.id(), "safety_alerts_channel_id": null,
            "public_updates_channel_id": self.id(), "premium_progress_bar_enabled": false, "nsfw": false, "nsfw_level": 0,
            "joined_at": "2025-03-04T10:11:12.345000+00:00", "large": false, "unavailable": false, "member_count": members.len(),
            "roles": (0..20).map(|position| self.role(position)).collect::<Vec<_>>(),
            "channels": (0..40).map(|position| self.channel(position)).collect::<Vec<_>>(),
            "emojis": (0..15).map(|_| self.emoji()).collect::<Vec<_>>(),
            "members": members, "stickers": [], "voice_states": [], "threads": [], "presences": [], "stage_instances": [],
            "guild_scheduled_events": [], "soundboard_sounds": [], "version": 1_766_800_000_123u64, "lazy": true, "application_command_counts": {},
        })
    }

    fn channel(&mut self, position: u32) -> Value {
        let voice = position % 8 == 7;
        let overwrites: Vec<Value> = (0..self.rng.u8(..4))
            .map(|_| json!({ "type": 0, "id": self.id(), "deny": "1024", "allow": "0" }))
            .collect();
        let mut channel = json!({
            "id": self.id(), "type": if voice { 2 } else { 0 }, "name": self.words(1, 3), "position": position, "flags": 0, "parent_id": self.id(),
            "last_message_id": self.id(), "rate_limit_per_user": 0, "nsfw": false, "permission_overwrites": overwrites,
        });
        if voice {
            channel["bitrate"] = 64_000.into();
            channel["user_limit"] = 0.into();
            channel["rtc_region"] = Value::Null;
        } else {
            channel["topic"] = if self.rng.bool() { self.words(3, 12).into() } else { Value::Null };
            channel["last_pin_timestamp"] = "2025-03-04T10:11:12+00:00".into();
        }
        channel
    }

    fn role(&mut self, position: u32) -> Value {
        json!({
            "id": self.id(), "name": self.words(1, 2), "permissions": "2248473465835073", "position": position, "color": 3_447_003,
            "colors": { "primary_color": 3_447_003, "secondary_color": null, "tertiary_color": null }, "hoist": false, "managed": false,
            "mentionable": false, "icon": null, "unicode_emoji": null, "flags": 0, "version": 1_766_800_000_123u64,
        })
    }

    fn emoji(&mut self) -> Value {
        json!({ "id": self.id(), "name": "blob_wave", "roles": [], "require_colons": true, "managed": false, "animated": self.rng.bool(), "available": true })
    }

    /// A member without the user.
    fn member(&mut self) -> Value {
        let roles: Vec<String> = (0..self.rng.u8(..6)).map(|_| self.id()).collect();
        let nick = if self.rng.u8(..4) == 0 { self.words(1, 2).into() } else { Value::Null };
        json!({
            "roles": roles, "premium_since": null, "pending": false, "nick": nick, "mute": false, "joined_at": "2024-06-07T08:09:10.111000+00:00",
            "flags": 0, "deaf": false, "communication_disabled_until": null, "banner": null, "avatar": null,
        })
    }

    fn user(&mut self) -> Value {
        user(self.rng.u64(..80_000))
    }

    fn words(&mut self, least: usize, most: usize) -> String {
        let count = self.rng.usize(least..=most);
        (0..count).map(|_| *self.rng.choice(WORDS).unwrap()).collect::<Vec<_>>().join(" ")
    }

    fn hash(&mut self) -> String {
        format!("a_{:032x}", self.rng.u128(..))
    }

    /// An ID that was not used before.
    fn id(&mut self) -> String {
        self.next_id += (1 << 22) + self.rng.u64(..4096);
        self.next_id.to_string()
    }

    /// One of the IDs that are used again and again.
    fn old(&mut self, count: u64) -> String {
        (FIRST_ID + (self.rng.u64(..count) << 22)).to_string()
    }
}

/// The same number is always the same user.
fn user(number: u64) -> Value {
    let mut rng = Rng::with_seed(number);
    let avatar = if rng.u8(..4) == 0 { Value::Null } else { format!("{:032x}", rng.u128(..)).into() };
    json!({
        "username": format!("user.{:x}", rng.u32(..)), "public_flags": 0, "primary_guild": null, "id": (FIRST_ID + (number << 22)).to_string(),
        "global_name": format!("User {number}"), "display_name_styles": null, "discriminator": "0", "collectibles": null, "bot": false,
        "avatar_decoration_data": null, "avatar": avatar,
    })
}

/// The first event of a session.
pub fn ready(gateway: &str) -> Value {
    json!({
        "v": 10, "user_settings": {}, "session_type": "normal", "session_id": "f3b2c1a0", "resume_gateway_url": gateway, "relationships": [],
        "private_channels": [], "presences": [], "guilds": [], "guild_join_requests": [], "geo_ordered_rtc_regions": [], "shard": [0, 1],
        "application": { "id": APPLICATION_ID.to_string(), "flags": 565_248 }, "user": me(), "_trace": [],
    })
}

pub fn me() -> Value {
    json!({
        "verified": true, "username": "bench", "primary_guild": null, "mfa_enabled": true, "id": APPLICATION_ID.to_string(), "global_name": null,
        "flags": 0, "public_flags": 0, "email": null, "discriminator": "1234", "bot": true, "avatar": null, "locale": "en-US",
    })
}

pub fn application() -> Value {
    json!({
        "id": APPLICATION_ID.to_string(), "name": "bench", "icon": null, "description": "", "summary": "", "type": null, "is_monetized": false,
        "bot": me(), "bot_public": true, "bot_require_code_grant": false, "integration_types_config": { "0": {} },
        "verify_key": "1c0ffb2b5b0a4f6d8c4c1e1b3f5d7a9e0c2b4d6f8a1c3e5b7d9f0a2c4e6b8d0f", "flags": 565_248, "hook": true, "redirect_uris": [],
        "interactions_endpoint_url": null, "role_connections_verification_url": null, "owner": user(1), "approximate_guild_count": 1000,
        "approximate_user_install_count": 0, "team": null,
    })
}

/// Someone uses `/ping`.
pub fn interaction(id: u64) -> Value {
    let mut data = Data::new();
    let (mut member, channel) = (data.member(), data.channel(0));
    member["user"] = user(2);
    member["permissions"] = "2248473465835073".into();
    json!({
        "version": 1, "type": 2, "token": format!("aW50ZXJhY3Rpb246{id}"), "member": member, "locale": "en-US", "id": id.to_string(),
        "guild_locale": "en-US", "guild_id": data.old(1), "guild": { "locale": "en-US", "id": data.old(1), "features": [] },
        "entitlements": [], "entitlement_sku_ids": [], "data": { "type": 1, "name": "ping", "id": "1300000000000000001" }, "context": 0,
        "channel_id": channel["id"], "channel": channel, "authorizing_integration_owners": { "0": data.old(1) },
        "attachment_size_limit": 10_485_760, "app_permissions": "2248473465835073", "application_id": APPLICATION_ID.to_string(),
    })
}
