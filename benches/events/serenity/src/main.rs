//! Serenity with a handler for every event of the mix, or only for messages. The cache is off,
//! because the others have none here either.

use bench_common::{METER, env};
use serenity::all::*;

struct All;
struct Messages;

#[serenity::async_trait]
impl EventHandler for All {
    async fn ready(&self, _: Context, _: Ready) {
        METER.ready();
    }
    async fn message(&self, _: Context, _: Message) {
        METER.handled();
    }
    async fn message_update(&self, _: Context, _: Option<Message>, _: Option<Message>, _: MessageUpdateEvent) {
        METER.handled();
    }
    async fn message_delete(&self, _: Context, _: ChannelId, _: MessageId, _: Option<GuildId>) {
        METER.handled();
    }
    async fn reaction_add(&self, _: Context, _: Reaction) {
        METER.handled();
    }
    async fn reaction_remove(&self, _: Context, _: Reaction) {
        METER.handled();
    }
    async fn typing_start(&self, _: Context, _: TypingStartEvent) {
        METER.handled();
    }
    async fn presence_update(&self, _: Context, _: Presence) {
        METER.handled();
    }
    async fn guild_member_addition(&self, _: Context, _: Member) {
        METER.handled();
    }
    async fn guild_member_update(&self, _: Context, _: Option<Member>, _: Option<Member>, _: GuildMemberUpdateEvent) {
        METER.handled();
    }
    async fn guild_member_removal(&self, _: Context, _: GuildId, _: User, _: Option<Member>) {
        METER.handled();
    }
    async fn voice_state_update(&self, _: Context, _: Option<VoiceState>, _: VoiceState) {
        METER.handled();
    }
    async fn channel_update(&self, _: Context, _: Option<GuildChannel>, _: GuildChannel) {
        METER.handled();
    }
    async fn guild_role_update(&self, _: Context, _: Option<Role>, _: Role) {
        METER.handled();
    }
}

#[serenity::async_trait]
impl EventHandler for Messages {
    async fn ready(&self, _: Context, _: Ready) {
        METER.ready();
    }
    async fn message(&self, _: Context, _: Message) {
        METER.handled();
    }
}

#[tokio::main]
async fn main() {
    let http = HttpBuilder::new(env("DISCORD_TOKEN")).proxy(env("BENCH_API")).ratelimiter_disabled(true).build();
    let client = ClientBuilder::new_with_http(http, GatewayIntents::all());
    let client = if env("BENCH_HANDLE") == "all" { client.event_handler(All) } else { client.event_handler(Messages) };
    client.await.unwrap().start().await.unwrap();
}
