//! Serenity's cache, which cannot be told to leave out resources or fields.

use std::alloc::System;

use bench_common::{env, report_memory};
use cap::Cap;
use serenity::all::*;

#[global_allocator]
static ALLOCATOR: Cap<System> = Cap::new(System, usize::MAX);

struct Handler;

#[serenity::async_trait]
impl EventHandler for Handler {
    async fn ready(&self, _: Context, _: Ready) {
        report_memory(&ALLOCATOR, "ready");
    }

    async fn message(&self, ctx: Context, message: Message) {
        drop(message);
        let (mut roles, mut emojis, mut members) = (0, 0, 0);
        for id in ctx.cache.guilds() {
            let guild = ctx.cache.guild(id).unwrap();
            roles += guild.roles.len();
            emojis += guild.emojis.len();
            members += guild.members.len();
        }
        let (guilds, channels) = (ctx.cache.guild_count(), ctx.cache.guild_channel_count());
        println!("entries {guilds} {channels} {roles} {emojis} {members} {}", ctx.cache.user_count());
        report_memory(&ALLOCATOR, "done");
    }
}

#[tokio::main]
async fn main() {
    let http = HttpBuilder::new(env("DISCORD_TOKEN")).proxy(env("BENCH_API")).ratelimiter_disabled(true).build();
    let mut client = ClientBuilder::new_with_http(http, GatewayIntents::all()).event_handler(Handler).await.unwrap();
    client.start().await.unwrap();
}
