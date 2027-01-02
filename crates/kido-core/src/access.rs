//! What members may do, worked out from the cache. Discord is only asked for what is not in it.

use std::cmp::Reverse;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::cache::{Caches, Projection};
use crate::client::Client;
use crate::http::HttpError;
use crate::model::*;

/// What permissions depend on. Small, because every guild, role and channel has one.
#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct GuildAccess {
    owner_id: UserId,
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct RoleAccess {
    permissions: Permissions,
    position: i32,
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct ChannelAccess {
    kind: ChannelType,
    parent_id: Option<ChannelId>,
    nsfw: bool,
    overwrites: Box<[PermissionOverwrite]>,
}

/// The roles of the bot itself.
#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct MemberAccess {
    roles: Box<[RoleId]>,
    timed_out_until: Option<Timestamp>,
}

impl Projection for GuildAccess {
    type Of = Guild;

    fn project(guild: &Guild) -> Self {
        Self { owner_id: guild.owner_id }
    }
}

impl Projection for RoleAccess {
    type Of = Role;

    fn project(role: &Role) -> Self {
        Self { permissions: role.permissions, position: role.position }
    }
}

impl Projection for ChannelAccess {
    type Of = Channel;

    fn project(channel: &Channel) -> Self {
        Self {
            kind: channel.kind,
            parent_id: channel.parent_id,
            nsfw: channel.nsfw,
            overwrites: channel.permission_overwrites.as_slice().into(),
        }
    }
}

impl Projection for MemberAccess {
    type Of = Member;

    fn project(member: &Member) -> Self {
        Self { roles: member.roles.as_slice().into(), timed_out_until: member.communication_disabled_until }
    }
}

fn is_thread(kind: ChannelType) -> bool {
    matches!(kind, ChannelType::PublicThread | ChannelType::PrivateThread | ChannelType::AnnouncementThread)
}

/// Finds something that [`Caching::keep_permissions`](crate::cache::Caching::keep_permissions) keeps, or that
/// the bot keeps as a whole.
macro_rules! find {
    ($cache:expr, $access:ident of $whole:ident, $key:expr) => {
        match $cache.find::<$access>($key).await {
            Some(access) => Some(Arc::unwrap_or_clone(access)),
            None => $cache.find::<$whole>($key).await.map(|whole| $access::project(&whole)),
        }
    };
}

/// Whether a channel is age-restricted. A thread is, if the channel it is in is.
pub(crate) async fn nsfw<S>(client: &Client<S>, guild: GuildId, id: ChannelId) -> Result<bool, HttpError> {
    let channel = find_or_ask(client, guild, id).await?;
    match channel.parent_id.filter(|_| is_thread(channel.kind)) {
        Some(parent) => Ok(find_or_ask(client, guild, parent).await?.nsfw),
        None => Ok(channel.nsfw),
    }
}

async fn find_or_ask<S>(client: &Client<S>, guild: GuildId, id: ChannelId) -> Result<ChannelAccess, HttpError> {
    match find!(client.cache(), ChannelAccess of Channel, (guild, id)) {
        Some(channel) => Ok(channel),
        None => Ok(ChannelAccess::project(&client.http().get_channel(id).await?)),
    }
}

async fn cached_permissions(
    cache: &Caches,
    (guild, id, user): (GuildId, ChannelId, UserId),
    member: Option<&Member>,
) -> Option<Permissions> {
    let owner = find!(cache, GuildAccess of Guild, guild)?.owner_id;
    if owner == user {
        return Some(Permissions::from_bits_retain(!0));
    }
    let member = match member {
        Some(member) => MemberAccess::project(member),
        None => find!(cache, MemberAccess of Member, (guild, user))?,
    };
    let mut roles = Vec::with_capacity(member.roles.len() + 1);
    // Everyone has the role with the ID of the guild.
    for &role in [RoleId::new(guild.get())].iter().chain(&member.roles) {
        roles.push(find!(cache, RoleAccess of Role, (guild, role))?.permissions);
    }
    let total = Permissions::in_guild(roles);
    if total.contains(Permissions::ADMINISTRATOR) {
        return Some(total);
    }
    let channel = match find!(cache, ChannelAccess of Channel, (guild, id))? {
        // Only Discord knows who was added to a private thread.
        channel if channel.kind == ChannelType::PrivateThread => return None,
        channel if is_thread(channel.kind) => find!(cache, ChannelAccess of Channel, (guild, channel.parent_id?))?,
        channel => channel,
    };
    let total = total.in_channel(guild, user, &member.roles, &channel.overwrites);
    let timed_out = member.timed_out_until.is_some_and(|until| until > Timestamp::now());
    Some(if timed_out { total & (Permissions::VIEW_CHANNEL | Permissions::READ_MESSAGE_HISTORY) } else { total })
}

/// What a member may do in a channel. `member` is their member data, if it is at hand.
pub(crate) async fn permissions<S>(
    client: &Client<S>,
    guild: GuildId,
    channel: ChannelId,
    user: UserId,
    member: Option<&Member>,
) -> Result<Permissions, HttpError> {
    match cached_permissions(client.cache(), (guild, channel, user), member).await {
        Some(permissions) => Ok(permissions),
        None => Ok(client.http().get_channel_member_permissions(channel, user).await?.permissions),
    }
}

/// Somebody in a guild, with their member data if it is at hand.
pub(crate) type Person<'a> = (UserId, Option<&'a Member>);

/// Where somebody stands because of their highest role. Of two roles at the same height, the older one counts
/// more. `None` without roles.
type Rank = Option<(i32, Reverse<RoleId>)>;

/// Whether Discord would let somebody act on a member, as far as roles decide it.
pub(crate) async fn can_moderate<S>(
    client: &Client<S>,
    guild: GuildId,
    actor: Person<'_>,
    target: Person<'_>,
) -> Result<bool, HttpError> {
    let known = find!(client.cache(), GuildAccess of Guild, guild);
    let (owner, asked) = match known {
        Some(access) => (access.owner_id, None),
        None => {
            let guild = client.http().get_guild(guild).await?;
            (guild.owner_id, Some(guild.roles))
        }
    };
    if actor.0 == target.0 || target.0 == owner {
        return Ok(false);
    }
    if actor.0 == owner {
        return Ok(true);
    }
    let Some(actor) = roles_of(client, guild, actor).await? else { return Ok(false) };
    // Somebody who is not there can still be banned.
    let Some(target) = roles_of(client, guild, target).await? else { return Ok(true) };
    let roles = match asked {
        Some(roles) => roles,
        None => match (rank(client.cache(), guild, &actor).await, rank(client.cache(), guild, &target).await) {
            (Some(actor), Some(target)) => return Ok(actor > target),
            _ => client.http().list_guild_roles(guild).await?,
        },
    };
    let rank = |own: &[RoleId]| -> Rank {
        roles.iter().filter(|role| own.contains(&role.id)).map(|role| (role.position, Reverse(role.id))).max()
    };
    Ok(rank(&actor) > rank(&target))
}

/// `None` if they are not in the guild.
async fn roles_of<S>(
    client: &Client<S>,
    guild: GuildId,
    (user, member): Person<'_>,
) -> Result<Option<Box<[RoleId]>>, HttpError> {
    if let Some(member) = member {
        return Ok(Some(member.roles.as_slice().into()));
    }
    if let Some(member) = find!(client.cache(), MemberAccess of Member, (guild, user)) {
        return Ok(Some(member.roles));
    }
    match client.http().get_guild_member(guild, user).await {
        Ok(member) => Ok(Some(member.roles.into())),
        Err(error) if error.discord().is_some_and(|error| error.status == 404) => Ok(None),
        Err(error) => Err(error),
    }
}

/// The outer `None` means that a role is not in the cache.
async fn rank(cache: &Caches, guild: GuildId, roles: &[RoleId]) -> Option<Rank> {
    let mut rank = None;
    for &role in roles {
        rank = rank.max(Some((find!(cache, RoleAccess of Role, (guild, role))?.position, Reverse(role))));
    }
    Some(rank)
}
