//! Watches a bot for a long time and writes down what a short test cannot show.

use std::io::Write;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use kido::client::ClientBuilder;
use kido::gateway::{ShardInfo, ShardStatus};
use kido::plugin::Plugin;
use kido::prelude::*;

/// Prints a line of CSV at every interval: connections, refused requests, events and memory so far.
pub struct Soak {
    /// Time between two lines.
    pub every: Duration,
}

#[derive(Default)]
struct Counts {
    events: AtomicU64,
    requests: AtomicU64,
    rate_limited: AtomicU64,
    failed: AtomicU64,
}

impl<S: State> Plugin<S> for Soak {
    fn install(self, bot: ClientBuilder<S>) -> ClientBuilder<S> {
        let counts = Arc::new(Counts::default());
        let (events, requests) = (counts.clone(), counts.clone());
        bot.observe_events(move |_| {
            events.events.fetch_add(1, Ordering::Relaxed);
        })
        .observe_requests(move |request| {
            requests.requests.fetch_add(1, Ordering::Relaxed);
            match request.status.map(|status| status.as_u16()) {
                Some(429) => requests.rate_limited.fetch_add(1, Ordering::Relaxed),
                Some(..400) => 0,
                _ => requests.failed.fetch_add(1, Ordering::Relaxed),
            };
        })
        .on_start(move |client| async move {
            tokio::spawn(watch(client, counts, self.every));
            Ok(())
        })
    }
}

/// Ends together with the bot.
async fn watch<S: State>(client: Client<S>, counts: Arc<Counts>, every: Duration) {
    println!("minutes,connected,shards,identifies,resumes,missed_heartbeats,events,requests,429,failed,memory_kib");
    let start = Instant::now();
    loop {
        let shards: Vec<_> = client.shards().iter().collect();
        let sum = |count: fn(&ShardInfo) -> u32| shards.iter().map(count).sum::<u32>();
        let line = [
            format!("{:.1}", start.elapsed().as_secs_f64() / 60.0),
            shards.iter().filter(|shard| shard.status == ShardStatus::Connected).count().to_string(),
            shards.len().to_string(),
            sum(|shard| shard.identifies).to_string(),
            sum(|shard| shard.resumes).to_string(),
            sum(|shard| shard.missed_heartbeats).to_string(),
            counts.events.load(Ordering::Relaxed).to_string(),
            counts.requests.load(Ordering::Relaxed).to_string(),
            counts.rate_limited.load(Ordering::Relaxed).to_string(),
            counts.failed.load(Ordering::Relaxed).to_string(),
            memory_stats::memory_stats().map_or(0, |memory| memory.physical_mem / 1024).to_string(),
        ];
        println!("{}", line.join(","));
        // A file on the other end of a pipe should always be up to date.
        let _ = std::io::stdout().flush();
        tokio::select! {
            () = tokio::time::sleep(every) => {}
            () = client.stopping() => return,
        }
    }
}
