use std::any::Any;
use std::sync::Arc;

use super::{Key, Projection, users};
use crate::gateway::{Decode, decoder};
use crate::model::event::*;
use crate::model::presence::{Presence, Status};
use crate::model::*;

/// Something that can be kept. Implemented for the types that Discord sends updates about.
pub trait Resource: sealed::Feed + Sized + Send + Sync + 'static {
    /// What it belongs to: `GuildId`, `ChannelId` for messages, or `()` for guilds and users.
    type Scope: sealed::ToScope;
    /// Its ID.
    type Id: From<u64>;
    /// How an entry is found: its ID, together with that of its guild or channel if it has one.
    type Key: Into<Key>;
    /// Short name, such as `member`.
    const NAME: &'static str;
    /// Intents needed to hear about changes.
    const INTENTS: Intents;
}

/// What an event changes.
#[derive(Debug)]
pub enum Change<'a, R> {
    Set(Vec<(Key, &'a R)>),
    /// The same for what the event only describes.
    Make(Key, Box<R>),
    Remove(Vec<Key>),
    /// Everything in a scope is gone.
    Clear(u64),
    /// This is now everything in a scope.
    Replace(u64, Vec<(Key, &'a R)>),
}

pub(super) mod sealed {
    use std::any::Any;

    use super::{Change, Decode, EventKind};

    /// The guild or channel of an entry, 0 for none.
    pub trait ToScope {
        fn raw(self) -> u64;
    }

    /// How events change a resource. Hidden, because it can change with every event Discord adds.
    pub trait Feed: Sized {
        fn events() -> Vec<(EventKind, Decode)>;
        fn change(kind: EventKind, event: &(dyn Any + Send + Sync)) -> Option<Change<'_, Self>>;
    }
}

impl sealed::ToScope for () {
    fn raw(self) -> u64 {
        0
    }
}

impl sealed::ToScope for GuildId {
    fn raw(self) -> u64 {
        self.get()
    }
}

impl sealed::ToScope for ChannelId {
    fn raw(self) -> u64 {
        self.get()
    }
}

/// How an [`Invite`] is found in the cache: made from its code, `(guild_id, "abc".into())`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct InviteKey(u64);

impl InviteKey {
    fn get(self) -> u64 {
        self.0
    }
}

impl From<u64> for InviteKey {
    fn from(key: u64) -> Self {
        Self(key)
    }
}

impl From<&str> for InviteKey {
    fn from(code: &str) -> Self {
        // FNV-1a, because other processes and later versions must find the same number.
        Self(
            code.bytes()
                .fold(0xCBF2_9CE4_8422_2325, |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01B3)),
        )
    }
}

macro_rules! keys {
    ($($id:ident),*; $($scope:ident + $inner:ident),*) => {
        $(impl From<$id> for Key {
            fn from(id: $id) -> Self {
                Self { scope: 0, id: id.get() }
            }
        })*
        $(impl From<($scope, $inner)> for Key {
            fn from((scope, id): ($scope, $inner)) -> Self {
                Self { scope: scope.get(), id: id.get() }
            }
        })*
    };
}

keys!(GuildId, UserId; GuildId + ChannelId, GuildId + UserId, GuildId + RoleId, GuildId + EmojiId, GuildId + StickerId,
    GuildId + SoundId, GuildId + StageInstanceId, GuildId + ScheduledEventId, GuildId + AutoModerationRuleId, GuildId + InviteKey, ChannelId + MessageId);

macro_rules! resources {
    ($($name:literal $resource:ident[$scope:ty, $id:ty, $key:ty] ($($intent:ident)|+) {
        $($event:ident($value:pat) => $change:expr,)*
    })*) => {$(
        impl Resource for $resource {
            type Scope = $scope;
            type Id = $id;
            type Key = $key;
            const NAME: &'static str = $name;
            const INTENTS: Intents = Intents::empty()$(.union(Intents::$intent))+;
        }

        impl sealed::Feed for $resource {
            fn events() -> Vec<(EventKind, Decode)> {
                vec![$(decoder::<$event>()),*]
            }

            fn change(kind: EventKind, event: &(dyn Any + Send + Sync)) -> Option<Change<'_, Self>> {
                match kind {
                    $($event::KIND => {
                        let $value = event.downcast_ref::<$event>()?;
                        $change
                    })*
                    _ => None,
                }
            }
        }
    )*};
}

/// Keys for things in a guild.
fn inside<R, I>(guild: GuildId, items: &[R], id: impl Fn(&R) -> Option<I>) -> Vec<(Key, &R)>
where
    (GuildId, I): Into<Key>,
{
    items.iter().filter_map(|item| Some(((guild, id(item)?).into(), item))).collect()
}

fn set<R>(key: impl Into<Key>, value: &R) -> Option<Change<'_, R>> {
    Some(Change::Set(vec![(key.into(), value)]))
}

fn remove<'a, R>(key: impl Into<Key>) -> Option<Change<'a, R>> {
    Some(Change::Remove(vec![key.into()]))
}

/// The bot left the guild. An outage changes nothing.
fn left<'a, R>(event: &GuildDelete) -> Option<Change<'a, R>> {
    (!event.unavailable).then(|| Change::Clear(event.id.get()))
}

/// The start of a guild, which has everything in it.
fn whole<'a, R, I>(guild: &'a Guild, items: &'a [R], id: impl Fn(&R) -> Option<I>) -> Option<Change<'a, R>>
where
    (GuildId, I): Into<Key>,
{
    (!guild.unavailable).then(|| Change::Replace(guild.id.get(), inside(guild.id, items, id)))
}

fn channel_key(channel: &Channel) -> Option<Key> {
    Some((channel.guild_id?, channel.id).into())
}

fn member_key(member: &Member) -> Option<UserId> {
    Some(member.user.as_ref()?.id)
}

fn channel_gone<'a, R>(channel: &Channel) -> Option<Change<'a, R>> {
    Some(Change::Clear(channel.id.get()))
}

/// An archived thread is like a deleted one: Discord no longer mentions it when the bot starts.
fn thread(channel: &Channel) -> Option<Change<'_, Channel>> {
    match &channel.thread_metadata {
        Some(metadata) if metadata.archived => remove(channel_key(channel)?),
        _ => set(channel_key(channel)?, channel),
    }
}

/// Discord does not send offline members when a guild starts, so they are not kept either.
fn presence(guild: GuildId, presence: &Presence) -> Option<Change<'_, Presence>> {
    let key = (guild, presence.user.id);
    if presence.status == Status::Offline { remove(key) } else { set(key, presence) }
}

resources! {
    "guild" Guild[(), GuildId, GuildId] (GUILDS) {
        GuildCreate(guild) => if guild.unavailable { None } else { set(guild.id, &guild.0) },
        GuildUpdate(guild) => set(guild.id, &guild.0),
        GuildDelete(guild) => if guild.unavailable { None } else { remove(guild.id) },
    }
    "channel" Channel[GuildId, ChannelId, (GuildId, ChannelId)] (GUILDS) {
        GuildCreate(guild) => {
            if guild.unavailable {
                return None;
            }
            let mut channels = inside(guild.id, &guild.channels, |channel| Some(channel.id));
            channels.extend(inside(guild.id, &guild.threads, |thread| Some(thread.id)));
            Some(Change::Replace(guild.id.get(), channels))
        },
        GuildDelete(guild) => left(guild),
        ChannelCreate(channel) => set(channel_key(channel)?, &channel.0),
        ChannelUpdate(channel) => set(channel_key(channel)?, &channel.0),
        ChannelDelete(channel) => remove(channel_key(channel)?),
        ThreadCreate(channel) => thread(channel),
        ThreadUpdate(channel) => thread(channel),
        ThreadDelete(channel) => remove(channel_key(channel)?),
        ThreadListSync(sync) => Some(Change::Set(inside(sync.guild_id, &sync.threads, |thread| Some(thread.id)))),
    }
    "role" Role[GuildId, RoleId, (GuildId, RoleId)] (GUILDS) {
        GuildCreate(guild) => whole(guild, &guild.roles, |role| Some(role.id)),
        GuildDelete(guild) => left(guild),
        GuildRoleCreate(event) => set((event.guild_id, event.role.id), &event.role),
        GuildRoleUpdate(event) => set((event.guild_id, event.role.id), &event.role),
        GuildRoleDelete(event) => remove((event.guild_id, event.role_id)),
    }
    "emoji" Emoji[GuildId, EmojiId, (GuildId, EmojiId)] (GUILDS | GUILD_EXPRESSIONS) {
        GuildCreate(guild) => whole(guild, &guild.emojis, |emoji| Some(emoji.id)),
        GuildDelete(guild) => left(guild),
        GuildEmojisUpdate(event) => {
            Some(Change::Replace(event.guild_id.get(), inside(event.guild_id, &event.emojis, |emoji| Some(emoji.id))))
        },
    }
    "sticker" Sticker[GuildId, StickerId, (GuildId, StickerId)] (GUILDS | GUILD_EXPRESSIONS) {
        GuildCreate(guild) => whole(guild, &guild.stickers, |sticker| Some(sticker.id)),
        GuildDelete(guild) => left(guild),
        GuildStickersUpdate(event) => {
            Some(Change::Replace(event.guild_id.get(), inside(event.guild_id, &event.stickers, |sticker| Some(sticker.id))))
        },
    }
    "soundboard_sound" SoundboardSound[GuildId, SoundId, (GuildId, SoundId)] (GUILDS | GUILD_EXPRESSIONS) {
        GuildCreate(guild) => whole(guild, &guild.soundboard_sounds, |sound| Some(sound.sound_id)),
        GuildDelete(guild) => left(guild),
        GuildSoundboardSoundCreate(sound) => set((sound.guild_id?, sound.sound_id), &sound.0),
        GuildSoundboardSoundUpdate(sound) => set((sound.guild_id?, sound.sound_id), &sound.0),
        GuildSoundboardSoundDelete(event) => remove((event.guild_id, event.sound_id)),
        GuildSoundboardSoundsUpdate(event) => {
            Some(Change::Set(inside(event.guild_id, &event.soundboard_sounds, |sound| Some(sound.sound_id))))
        },
    }
    "member" Member[GuildId, UserId, (GuildId, UserId)] (GUILDS | GUILD_MEMBERS) {
        // Large guilds only send some of their members here, so the others are left as they are.
        GuildCreate(guild) => Some(Change::Set(inside(guild.id, &guild.members, member_key))),
        GuildDelete(guild) => left(guild),
        GuildMemberAdd(member) => set((member.guild_id?, member_key(member)?), &member.0),
        GuildMemberUpdate(member) => set((member.guild_id?, member_key(member)?), &member.0),
        GuildMemberRemove(event) => remove((event.guild_id, event.user.id)),
        GuildMembersChunk(chunk) => Some(Change::Set(inside(chunk.guild_id, &chunk.members, member_key))),
    }
    "user" User[(), UserId, UserId] (GUILDS | GUILD_MEMBERS) {
        GuildCreate(guild) => users(&guild.members),
        GuildMemberAdd(member) => users(std::slice::from_ref(&member.0)),
        GuildMemberUpdate(member) => users(std::slice::from_ref(&member.0)),
        GuildMembersChunk(chunk) => users(&chunk.members),
        UserUpdate(user) => set(user.id, &user.0),
    }
    "presence" Presence[GuildId, UserId, (GuildId, UserId)] (GUILDS | GUILD_PRESENCES) {
        GuildCreate(guild) => whole(guild, &guild.presences, |presence| Some(presence.user.id)),
        GuildDelete(guild) => left(guild),
        GuildMemberRemove(event) => remove((event.guild_id, event.user.id)),
        PresenceUpdate(event) => presence(event.guild_id?, &event.0),
    }
    "voice_state" VoiceState[GuildId, UserId, (GuildId, UserId)] (GUILDS | GUILD_VOICE_STATES) {
        GuildCreate(guild) => whole(guild, &guild.voice_states, |state| Some(state.user_id)),
        GuildDelete(guild) => left(guild),
        VoiceStateUpdate(state) => match (state.guild_id?, state.channel_id) {
            (guild, Some(_)) => set((guild, state.user_id), &state.0),
            (guild, None) => remove((guild, state.user_id)),
        },
    }
    "stage_instance" StageInstance[GuildId, StageInstanceId, (GuildId, StageInstanceId)] (GUILDS) {
        GuildCreate(guild) => whole(guild, &guild.stage_instances, |stage| Some(stage.id)),
        GuildDelete(guild) => left(guild),
        StageInstanceCreate(stage) => set((stage.guild_id, stage.id), &stage.0),
        StageInstanceUpdate(stage) => set((stage.guild_id, stage.id), &stage.0),
        StageInstanceDelete(stage) => remove((stage.guild_id, stage.id)),
    }
    "scheduled_event" ScheduledEvent[GuildId, ScheduledEventId, (GuildId, ScheduledEventId)] (GUILDS | GUILD_SCHEDULED_EVENTS) {
        GuildCreate(guild) => whole(guild, &guild.guild_scheduled_events, |event| Some(event.id)),
        GuildDelete(guild) => left(guild),
        GuildScheduledEventCreate(event) => set((event.guild_id, event.id), &event.0),
        GuildScheduledEventUpdate(event) => set((event.guild_id, event.id), &event.0),
        GuildScheduledEventDelete(event) => remove((event.guild_id, event.id)),
    }
    // The gateway only sends changes of these three. `Client::refresh_cache` gets what was there before.
    "ban" Ban[GuildId, UserId, (GuildId, UserId)] (GUILDS | GUILD_MODERATION) {
        GuildDelete(guild) => left(guild),
        GuildBanAdd(event) => {
            let ban = Ban { user: event.user.clone(), ..Ban::default() };
            Some(Change::Make((event.guild_id, event.user.id).into(), Box::new(ban)))
        },
        GuildBanRemove(event) => remove((event.guild_id, event.user.id)),
    }
    "invite" Invite[GuildId, InviteKey, (GuildId, InviteKey)] (GUILDS | GUILD_INVITES) {
        GuildDelete(guild) => left(guild),
        InviteCreate(event) => {
            Some(Change::Make((event.guild_id?, InviteKey::from(&*event.code)).into(), Box::new(event.to_invite())))
        },
        InviteDelete(event) => remove((event.guild_id?, InviteKey::from(&*event.code))),
    }
    "auto_moderation_rule" AutoModerationRule[GuildId, AutoModerationRuleId, (GuildId, AutoModerationRuleId)] (GUILDS | AUTO_MODERATION_CONFIGURATION) {
        GuildDelete(guild) => left(guild),
        AutoModerationRuleCreate(rule) => set((rule.guild_id, rule.id), &rule.0),
        AutoModerationRuleUpdate(rule) => set((rule.guild_id, rule.id), &rule.0),
        AutoModerationRuleDelete(rule) => remove((rule.guild_id, rule.id)),
    }
    "message" Message[ChannelId, MessageId, (ChannelId, MessageId)] (GUILDS | GUILD_MESSAGES | DIRECT_MESSAGES) {
        MessageCreate(message) => set((message.channel_id, message.id), &message.0),
        MessageUpdate(message) => set((message.channel_id, message.id), &message.0),
        MessageDelete(event) => remove((event.channel_id, event.id)),
        MessageDeleteBulk(event) => {
            Some(Change::Remove(event.ids.iter().map(|&id| (event.channel_id, id).into()).collect()))
        },
        ChannelDelete(channel) => channel_gone(channel),
        ThreadDelete(channel) => channel_gone(channel),
    }
}

fn users(members: &[Member]) -> Option<Change<'_, User>> {
    let users = members.iter().filter_map(|member| member.user.as_deref());
    Some(Change::Set(users.map(|user| (user.id.into(), user)).collect()))
}

/// The guild without what would not stay up to date here: its lists, such as members, channels and
/// roles, which are resources of their own, and what only arrives when the bot starts, such as
/// `member_count`.
impl Projection for Guild {
    type Of = Self;

    fn project(guild: &Self) -> Self {
        macro_rules! guild {
            (keep: $($keep:ident)*; leave_out: $($leave_out:ident)*) => {
                // Cloning the guild first would copy all of its members.
                Self { $($keep: guild.$keep.clone(),)* $($leave_out: Default::default(),)* }
            };
        }
        guild! {
            keep: id name icon description home_header splash discovery_splash features banner owner_id application_id
                region afk_channel_id afk_timeout system_channel_id system_channel_flags widget_enabled widget_channel_id
                verification_level default_message_notifications mfa_level explicit_content_filter max_presences
                max_members max_stage_video_channel_users max_video_channel_users vanity_url_code premium_tier
                premium_subscription_count preferred_locale rules_channel_id safety_alerts_channel_id
                public_updates_channel_id premium_progress_bar_enabled premium_progress_bar_enabled_user_updated_at nsfw
                nsfw_level incidents_data unavailable;
            leave_out: roles emojis stickers approximate_member_count approximate_presence_count joined_at large member_count
                voice_states members channels threads presences stage_instances guild_scheduled_events soundboard_sounds
        }
    }
}

impl Projection for Member {
    type Of = Self;

    fn project(member: &Self) -> Self {
        member.clone()
    }

    fn keep(member: &Self, key: Key) -> Arc<Self> {
        let user = member.user.as_ref().map(|user| users::share(user, || user.clone()));
        // Discord leaves out the guild when it sends many members at once.
        Arc::new(Self { guild_id: Some(GuildId::new(key.scope)), user, ..member.clone() })
    }
}

macro_rules! whole_projections {
    ($($resource:ident)*) => {$(
        /// Keeps every field.
        impl Projection for $resource {
            type Of = Self;

            fn project(resource: &Self) -> Self {
                resource.clone()
            }
        }
    )*};
}

whole_projections! {
    Channel Role Emoji Sticker SoundboardSound Presence VoiceState StageInstance ScheduledEvent Message Ban Invite
        AutoModerationRule
}

/// Keeps every field.
impl Projection for User {
    type Of = Self;

    fn project(user: &Self) -> Self {
        user.clone()
    }

    fn keep(user: &Self, _: Key) -> Arc<Self> {
        users::share(user, || Arc::new(user.clone()))
    }
}
