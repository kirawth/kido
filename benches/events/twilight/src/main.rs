//! Twilight with a handler for every event of the mix, or only for messages. Handlers run in tasks
//! of their own as in Twilight's template, or right in the loop with `BENCH_INLINE`.

use bench_common::{METER, env};
use twilight_gateway::{ConfigBuilder, Event, EventTypeFlags, Intents, Shard, ShardId, StreamExt as _};

async fn handle(event: Event) {
    match event {
        Event::Ready(_) => METER.ready(),
        Event::GatewayHello(_) | Event::GatewayHeartbeatAck | Event::GatewayHeartbeat => {}
        _ => METER.handled(),
    }
}

#[tokio::main]
async fn main() {
    let config = ConfigBuilder::new(env("DISCORD_TOKEN"), Intents::all()).proxy_url(env("BENCH_GATEWAY")).build();
    let mut shard = Shard::with_config(ShardId::ONE, config);
    let wanted = match env("BENCH_HANDLE").as_str() {
        "all" => EventTypeFlags::all(),
        _ => EventTypeFlags::READY | EventTypeFlags::MESSAGE_CREATE,
    };
    let inline = std::env::var_os("BENCH_INLINE").is_some();
    while let Some(event) = shard.next_event(wanted).await {
        let event = event.expect("the runner only sends valid events");
        if inline {
            handle(event).await;
        } else {
            tokio::spawn(handle(event));
        }
    }
}
