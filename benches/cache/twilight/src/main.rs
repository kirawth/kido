//! Twilight's cache of guilds, channels, roles, emojis, members and users.

use std::alloc::System;

use bench_common::{env, report_memory};
use cap::Cap;
use twilight_cache_inmemory::{DefaultInMemoryCache, ResourceType};
use twilight_gateway::{ConfigBuilder, Event, EventTypeFlags, Intents, Shard, ShardId, StreamExt as _};

#[global_allocator]
static ALLOCATOR: Cap<System> = Cap::new(System, usize::MAX);

#[tokio::main]
async fn main() {
    let config = ConfigBuilder::new(env("DISCORD_TOKEN"), Intents::all()).proxy_url(env("BENCH_GATEWAY")).build();
    let mut shard = Shard::with_config(ShardId::ONE, config);
    let kept = ResourceType::GUILD
        | ResourceType::CHANNEL
        | ResourceType::ROLE
        | ResourceType::EMOJI
        | ResourceType::MEMBER
        | ResourceType::USER;
    let cache = DefaultInMemoryCache::builder().resource_types(kept).build();
    while let Some(event) = shard.next_event(EventTypeFlags::all()).await {
        let event = event.expect("the runner only sends valid events");
        cache.update(&event);
        match event {
            Event::Ready(_) => report_memory(&ALLOCATOR, "ready"),
            Event::MessageCreate(_) => {
                let stats = cache.stats();
                println!(
                    "entries {} {} {} {} {} {}",
                    stats.guilds(),
                    stats.channels(),
                    stats.roles(),
                    stats.emojis(),
                    stats.members(),
                    stats.users()
                );
                drop(event);
                report_memory(&ALLOCATOR, "done");
            }
            _ => {}
        }
    }
}
