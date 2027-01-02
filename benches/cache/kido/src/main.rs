//! Kido's cache of guilds, channels, roles, emojis, members and users. Of members, it keeps the same
//! fields as Twilight, or everything including a copy of the user with `BENCH_WHOLE`.

use std::alloc::System;
use std::hint::black_box;
use std::sync::Arc;
use std::time::Instant;

use bench_common::{env, report_memory};
use cap::Cap;
use kido::cache::{Caches, Caching, InMemory, Policy, Projection};
use kido::model::event::{MessageCreate, Ready};
use kido::model::*;
use kido::prelude::*;
use serde::{Deserialize, Serialize};

#[global_allocator]
static ALLOCATOR: Cap<System> = Cap::new(System, usize::MAX);

/// The fields of Twilight's `CachedMember`.
#[derive(Clone, Serialize, Deserialize)]
struct SlimMember {
    avatar: Option<ImageHash>,
    avatar_decoration_data: Option<Box<AvatarDecoration>>,
    banner: Option<ImageHash>,
    communication_disabled_until: Option<Timestamp>,
    deaf: bool,
    flags: MemberFlags,
    joined_at: Option<Timestamp>,
    mute: bool,
    nick: Option<Box<str>>,
    pending: bool,
    premium_since: Option<Timestamp>,
    roles: Box<[RoleId]>,
}

impl Projection for SlimMember {
    type Of = Member;

    fn project(member: &Member) -> Self {
        Self {
            avatar: member.avatar.clone(),
            // Older versions have it without the box, and `compare` builds this with them.
            avatar_decoration_data: member.avatar_decoration_data.clone().map(Into::into),
            banner: member.banner.clone(),
            communication_disabled_until: member.communication_disabled_until,
            deaf: member.deaf,
            flags: member.flags,
            joined_at: member.joined_at,
            mute: member.mute,
            nick: member.nick.as_deref().map(Into::into),
            pending: member.pending,
            premium_since: member.premium_since,
            roles: member.roles.as_slice().into(),
        }
    }
}

async fn done(client: Client<()>, message: Arc<MessageCreate>) -> kido::Result {
    drop(message);
    let stats = client.cache().stats().await;
    let entries = |name| stats.iter().find(|kept| kept.resource == name).map_or(0, |kept| kept.entries);
    let [guilds, channels, roles, emojis, members, users] =
        ["guild", "channel", "role", "emoji", "member", "user"].map(entries);
    println!("entries {guilds} {channels} {roles} {emojis} {members} {users}");
    report_memory(&ALLOCATOR, "done");
    if std::env::var_os("BENCH_WHOLE").is_some() {
        reads(client.cache()).await;
    }
    Ok(())
}

/// Prints the nanoseconds that it takes to read one guild and one member.
async fn reads(cache: &Caches) {
    const READS: usize = 200_000;
    let guilds = cache.list::<Guild>(()).await;
    let (guild, _) = guilds.first().expect("there are guilds");
    let members = cache.list::<Member>(*guild).await;
    let (member, _) = members.first().expect("there are members");
    let start = Instant::now();
    for _ in 0..READS {
        black_box(cache.get::<Guild>(*guild).await);
    }
    let guilds = start.elapsed();
    let start = Instant::now();
    for _ in 0..READS {
        black_box(cache.get::<Member>((*guild, *member)).await);
    }
    let members = start.elapsed();
    println!("reads {} {}", guilds.as_nanos() / READS as u128, members.as_nanos() / READS as u128);
}

#[tokio::main]
async fn main() -> kido::Result {
    let everything = Policy::new();
    let caching = Caching::new(InMemory)
        .keep::<Guild>(everything)
        .keep::<Channel>(everything)
        .keep::<Role>(everything)
        .keep::<Emoji>(everything)
        .keep::<User>(everything);
    let caching = if std::env::var_os("BENCH_WHOLE").is_some() {
        caching.keep::<Member>(everything)
    } else {
        caching.keep::<SlimMember>(everything)
    };
    Client::builder(env("DISCORD_TOKEN"))
        .api_url(env("BENCH_API"))
        .intents(Intents::all())
        .cache(caching)
        .event(|_, _: Arc<Ready>| async {
            report_memory(&ALLOCATOR, "ready");
            Ok(())
        })
        .event(done)
        .run()
        .await
}
