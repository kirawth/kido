//! The summary, `shards` and `help`.

use std::sync::OnceLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use kido::Result;
use kido::gateway::ShardInfo;
use kido::handler::State;
use kido::model::Timestamp;

use crate::mode::{Mode, ModeContext, Output};
use crate::text::{bytes, counted, duration, table};
use crate::view::SUMMARY;

/// When the bot was put together, in seconds since 1970.
static STARTED: OnceLock<u64> = OnceLock::new();

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

pub(crate) fn modes<S: State>() -> Vec<Mode<S>> {
    STARTED.get_or_init(now);
    vec![
        Mode::new(SUMMARY, "Show how the bot is doing", summary),
        Mode::new("shards", "Show the connections to Discord", |ctx| async move {
            // In a cluster, only the process that runs a shard knows how it is doing.
            let mut shards: Vec<_> = match ctx.client().peers() {
                Some(peers) => peers.list().await?.into_iter().flat_map(|process| process.shards).collect(),
                None => ctx.client().shards().iter().collect(),
            };
            shards.sort_by_key(|shard| shard.id);
            let status = counted(shards.len(), "shard");
            let rows = shards.iter().map(|shard| {
                let counts = [shard.identifies, shard.resumes, shard.missed_heartbeats].map(|count| count.to_string());
                let [sessions, resumes, missed] = counts;
                [
                    shard.id.to_string(),
                    format!("{:?}", shard.status).to_lowercase(),
                    latency(shard),
                    sessions,
                    resumes,
                    missed,
                ]
            });
            let head = ["shard", "status", "ping", "sessions", "resumes", "missed heartbeats"];
            Ok(Output::code(table(head, rows.collect())).status(status))
        }),
        Mode::new("processes", "Show the processes the bot runs in", processes).alias("ps"),
        Mode::new("help", "List the modes, or explain one", help).alias("h").usage("help [mode]").once(),
    ]
}

fn latency(shard: &ShardInfo) -> String {
    shard.latency.map_or("-".to_owned(), duration)
}

async fn summary<S: State>(ctx: ModeContext<S>) -> Result<Output> {
    let client = ctx.client();
    let started = STARTED.get().copied().unwrap_or_default();
    let memory = memory_stats::memory_stats().map_or("?".to_owned(), |memory| bytes(memory.physical_mem as u64));
    let runtime = tokio::runtime::Handle::current().metrics();
    let shards: Vec<_> = client.shards().iter().collect();
    let slowest = shards.iter().filter_map(|shard| shard.latency).max().map_or("-".to_owned(), duration);
    let kept = client.cache().stats().await.into_iter().map(|stats| counted(stats.entries, stats.resource));
    let cache: Vec<_> = kept.collect();
    let lines = [
        format!("**Gyo** `{}` on `{} {}`", env!("CARGO_PKG_VERSION"), std::env::consts::OS, std::env::consts::ARCH),
        format!("Started <t:{started}:R>, process `{}`", std::process::id()),
        format!(
            "Memory: **{memory}** · {} · {}",
            counted(runtime.num_workers(), "worker thread"),
            counted(runtime.num_alive_tasks(), "task")
        ),
        format!("{} · slowest ping {slowest}", counted(shards.len(), "shard")),
        format!("Cache: {}", if cache.is_empty() { "none".to_owned() } else { cache.join(" · ") }),
        "-# `help` lists what else there is.".to_owned(),
    ];
    Ok(Output::markdown(lines.join("\n")))
}

async fn processes<S: State>(ctx: ModeContext<S>) -> Result<Output> {
    let Some(peers) = ctx.client().peers() else { return Ok(Output::code("The bot runs in this process alone.")) };
    let processes = peers.list().await?;
    let status = counted(processes.len(), "process").replace("processs", "processes");
    let rows = processes.iter().map(|process| {
        let here = if process.id == peers.id() { " (this one)" } else { "" };
        let shards: Vec<_> = process.shards.iter().map(|shard| shard.id.to_string()).collect();
        let shards = if shards.is_empty() { "-".to_owned() } else { shards.join(" ") };
        let runs = Timestamp::now().as_millis().abs_diff(process.started_at.as_millis());
        [format!("{}{here}", process.id), duration(Duration::from_millis(runs)), process.version.clone(), shards]
    });
    Ok(Output::code(table(["process", "runs for", "kido", "shards"], rows.collect())).status(status))
}

async fn help<S: State>(ctx: ModeContext<S>) -> Result<Output> {
    let modes = &ctx.console.modes;
    // Without the eval mode, everything unknown ends up here.
    let name = ctx.input().split_whitespace().next().unwrap_or_default().to_lowercase();
    if name.is_empty() {
        let rows = modes.list().map(|mode| {
            let names: Vec<_> = [&mode.name].into_iter().chain(&mode.aliases).map(String::as_str).collect();
            [names.join(", "), mode.description.clone()]
        });
        let flags = "Flags go before the code: --yes skips the question before risky input, --depth=3 shows \
                     more of a value. If the bot runs in several processes, --all runs the input in each of \
                     them, and --on=<process> in one.\n`help <mode>` explains one.";
        return Ok(Output::code(format!("{}\n\n{flags}", table(["mode", "what it does"], rows.collect()))));
    }
    let Some(mode) = modes.get(&name) else {
        return Ok(Output::code(format!("There is no mode `{name}`. `help` lists them.")).failed());
    };
    let mut text = format!("{}: {}\n\nUsage: {}", mode.name, mode.description, mode.usage);
    if !mode.aliases.is_empty() {
        text.push_str(&format!("\nAlso: {}", mode.aliases.join(", ")));
    }
    for (index, example) in mode.examples.iter().enumerate() {
        text.push_str(if index == 0 { "\n\nFor example:\n  " } else { "\n  " });
        text.push_str(example);
    }
    Ok(Output::code(text))
}
