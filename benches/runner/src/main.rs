//! Measures the bots in this workspace against a local stand-in for Discord.
//!
//! `cargo run --release -p bench-runner -- <events|cache|ping|build> [runs]`, after building everything with
//! `cargo build --release`.
//!
//! `compare <folder> [runs]` measures Kido's bots next to older builds of them in another folder, and fails if the
//! newer ones are more than 10% worse.

#![recursion_limit = "256"]

mod data;
mod discord;

use std::process::Stdio;
use std::time::{Duration, Instant, SystemTime};

use data::Data;
use discord::{Compression, Discord, Frames};
use tokio::io::{AsyncBufReadExt, BufReader, Lines};
use tokio::process::{Child, ChildStdout, Command};
use tokio::sync::mpsc;
use tokio::time::timeout;

const EVENTS: usize = 200_000;
const GUILDS: u64 = 1_000;
const INTERACTIONS: usize = 3_000;
const PATIENCE: Duration = Duration::from_secs(120);

/// A bot under test.
struct Bot {
    name: &'static str,
    program: &'static str,
    compression: Compression,
    env: &'static [(&'static str, &'static str)],
}

const fn bot(name: &'static str, program: &'static str, compression: Compression) -> Bot {
    Bot { name, program, compression, env: &[] }
}

struct Session {
    child: Child,
    output: Lines<BufReader<ChildStdout>>,
    discord: Discord,
    send: mpsc::Sender<Vec<u8>>,
}

impl Bot {
    async fn start(&self, frames: &mut Frames, env: &[(&str, &str)]) -> Session {
        self.start_from("", frames, env).await
    }

    /// Starts the program of another build, or of this one if the folder is empty.
    async fn start_from(&self, folder: &str, frames: &mut Frames, env: &[(&str, &str)]) -> Session {
        let discord = Discord::start().await;
        let program = match folder {
            "" => std::env::current_exe().unwrap().with_file_name(self.program),
            folder => std::path::absolute(folder).unwrap().join(self.program),
        };
        let mut child = Command::new(program)
            .env(
                "DISCORD_TOKEN",
                concat!("MTEwMDAwMDAwMDAwMDAwMDAwMQ", ".bench1.AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"),
            )
            .env("BENCH_API", &discord.api)
            .env("BENCH_GATEWAY", &discord.gateway)
            .envs(env.iter().copied())
            .envs(self.env.iter().copied())
            .stdout(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .unwrap_or_else(|error| {
                panic!("cannot start {}: {error}. Run `cargo build --release` first", self.program)
            });
        let output = BufReader::new(child.stdout.take().unwrap()).lines();
        let stream = timeout(PATIENCE, discord.connect(frames)).await.expect("the bot does not connect");
        let (send, bytes) = mpsc::channel(1);
        tokio::spawn(discord::send(stream, bytes));
        Session { child, output, discord, send }
    }
}

impl Session {
    /// The rest of the next line that starts with a word.
    async fn line(&mut self, start: &str) -> Vec<u64> {
        loop {
            let line = timeout(PATIENCE, self.output.next_line()).await.expect("the bot does not finish");
            let line = line.unwrap().expect("the bot stopped");
            if let Some(rest) = line.strip_prefix(start) {
                return rest.split_whitespace().map(|number| number.parse().unwrap()).collect();
            }
        }
    }

    async fn stop(mut self) {
        self.child.kill().await.unwrap();
    }
}

fn median(values: &mut [f64]) -> f64 {
    values.sort_by(f64::total_cmp);
    values[values.len() / 2]
}

async fn events(runs: usize) {
    let bots = [
        bot("Kido", "events-kido", Compression::ZlibStream),
        bot("Twilight", "events-twilight", Compression::ZstdStream),
        Bot {
            name: "Twilight, no tasks",
            env: &[("BENCH_INLINE", "1")],
            ..bot("", "events-twilight", Compression::ZstdStream)
        },
        bot("Serenity", "events-serenity", Compression::Payload),
    ];
    let (events, messages) = Data::new().events(EVENTS);
    let size: usize = events.iter().map(|(_, data)| data.to_string().len()).sum();
    println!("{EVENTS} events, {messages} of them messages, {} bytes on average", size / EVENTS);
    for (title, handle, expected) in
        [("every event handled", "all", EVENTS), ("only messages handled", "messages", messages)]
    {
        println!("\n{title}\n{:20} {:>12} {:>14}   events/s of each run", "", "events/s", "CPU µs/event");
        let mut results = vec![(Vec::new(), Vec::new()); bots.len()];
        for _ in 0..runs {
            for (bot, (rates, cpu)) in bots.iter().zip(&mut results) {
                let mut frames = Frames::new(bot.compression);
                let env = [("BENCH_HANDLE", handle), ("BENCH_EXPECTED", &expected.to_string())];
                let mut session = bot.start(&mut frames, &env).await;
                session.line("ready").await;
                let mut bytes = Vec::with_capacity(size);
                events.iter().for_each(|(kind, data)| frames.event(kind, data, &mut bytes));
                let start = Instant::now();
                session.send.send(bytes).await.unwrap();
                let used = session.line("done").await;
                rates.push(EVENTS as f64 / start.elapsed().as_secs_f64());
                cpu.push(used[0] as f64 / EVENTS as f64);
                session.stop().await;
            }
        }
        for (bot, (rates, cpu)) in bots.iter().zip(&mut results) {
            let all: Vec<String> = rates.iter().map(|rate| format!("{rate:.0}")).collect();
            println!("{:20} {:>12.0} {:>14.2}   {}", bot.name, median(rates), median(cpu), all.join(" "));
        }
    }
}

struct Filled {
    /// MiB for the guilds.
    heap: f64,
    process: f64,
    entries: Vec<u64>,
    /// Nanoseconds to read a guild and a member. Only Kido with whole members says that.
    reads: Vec<u64>,
}

/// Sends a bot its guilds.
async fn fill_cache(bot: &Bot, folder: &str) -> Filled {
    let mut data = Data::new();
    let guilds: Vec<_> = (0..GUILDS).map(|index| data.guild(index)).collect();
    let end = data.event("MESSAGE_CREATE");
    let mut frames = Frames::new(bot.compression);
    let mut session = bot.start_from(folder, &mut frames, &[]).await;
    let before = session.line("ready").await;
    let mut bytes = Vec::new();
    guilds.iter().for_each(|guild| frames.event("GUILD_CREATE", guild, &mut bytes));
    session.send.send(bytes).await.unwrap();
    // Serenity runs handlers and updates its cache at the same time, so let it finish first.
    tokio::time::sleep(Duration::from_secs(5)).await;
    let mut bytes = Vec::new();
    frames.event("MESSAGE_CREATE", &end, &mut bytes);
    session.send.send(bytes).await.unwrap();
    let entries = session.line("entries").await;
    let after = session.line("done").await;
    let reads =
        if bot.env.iter().any(|(name, _)| *name == "BENCH_WHOLE") { session.line("reads").await } else { Vec::new() };
    session.stop().await;
    let used = |index: usize| (after[index] as f64 - before[index] as f64) / (1024.0 * 1024.0);
    Filled { heap: used(0), process: used(1), entries, reads }
}

async fn cache() {
    let bots = [
        bot("Kido", "cache-kido", Compression::ZlibStream),
        Bot {
            name: "Kido, whole members",
            env: &[("BENCH_WHOLE", "1")],
            ..bot("", "cache-kido", Compression::ZlibStream)
        },
        bot("Twilight", "cache-twilight", Compression::ZstdStream),
        bot("Serenity", "cache-serenity", Compression::Payload),
    ];
    println!("{:20} {:>9} {:>12}   guilds, channels, roles, emojis, members, users", "", "heap MiB", "process MiB");
    for bot in &bots {
        let filled = fill_cache(bot, "").await;
        println!("{:20} {:>9.1} {:>12.1}   {:?}", bot.name, filled.heap, filled.process, filled.entries);
    }
}

async fn ping(runs: usize) {
    let bots = [
        bot("Kido", "ping-kido", Compression::ZlibStream),
        bot("Poise", "ping-poise", Compression::Payload),
        bot("Serenity", "ping-serenity", Compression::Payload),
        bot("Twilight", "ping-twilight", Compression::ZstdStream),
    ];
    println!("{:20} {:>9} {:>9} {:>9}   median µs of each run", "", "median µs", "p90 µs", "p99 µs");
    let mut results = vec![(Vec::new(), Vec::new()); bots.len()];
    for _ in 0..runs {
        for (bot, (times, medians)) in bots.iter().zip(&mut results) {
            let mut frames = Frames::new(bot.compression);
            let mut session = bot.start(&mut frames, &[]).await;
            tokio::time::sleep(Duration::from_secs(1)).await;
            let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_millis() as u64;
            let mut run = Vec::new();
            for number in 0..INTERACTIONS + 200 {
                let mut bytes = Vec::new();
                let id = ((now - 1_420_070_400_000) << 22) + number as u64;
                frames.event("INTERACTION_CREATE", &data::interaction(id), &mut bytes);
                let start = Instant::now();
                session.send.send(bytes).await.unwrap();
                let answered = timeout(PATIENCE, session.discord.answers.recv()).await.expect("no answer").unwrap();
                // The first ones open connections and fill caches.
                if number >= 200 {
                    run.push((answered - start).as_secs_f64() * 1e6);
                }
                // Real interactions do not come back to back either.
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
            times.extend_from_slice(&run);
            medians.push(format!("{:.0}", median(&mut run)));
            session.stop().await;
        }
    }
    for (bot, (times, medians)) in bots.iter().zip(&mut results) {
        let middle = median(times);
        let at = |share: f64| times[(times.len() as f64 * share) as usize];
        println!("{:20} {middle:>9.0} {:>9.0} {:>9.0}   {}", bot.name, at(0.9), at(0.99), medians.join(" "));
    }
}

/// Builds each `/ping` bot from nothing, with the sources already downloaded.
async fn build(runs: usize) {
    let workspace = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let target = workspace.join("target").join("clean");
    println!("{:20} {:>9} {:>11} {:>8}   seconds of each run", "", "seconds", "binary MiB", "crates");
    for (name, package) in
        [("Kido", "ping-kido"), ("Poise", "ping-poise"), ("Serenity", "ping-serenity"), ("Twilight", "ping-twilight")]
    {
        let cargo = |arguments: &[&str]| {
            let mut command = Command::new("cargo");
            command.args(arguments).args(["-p", package]).current_dir(workspace).env("CARGO_INCREMENTAL", "0");
            command
        };
        let tree = cargo(&["tree", "--prefix", "none", "-e", "normal,build", "--no-dedupe"]).output().await.unwrap();
        let tree = String::from_utf8(tree.stdout).unwrap();
        let crates: std::collections::BTreeSet<_> =
            tree.lines().map(|line| line.split(" (").next().unwrap_or(line)).collect();
        let (mut times, mut size) = (Vec::new(), 0);
        for _ in 0..runs {
            let _ = std::fs::remove_dir_all(&target);
            let start = Instant::now();
            let mut command = cargo(&["build", "--release", "--locked", "--offline", "--quiet"]);
            let built = command.arg("--target-dir").arg(&target);
            assert!(built.status().await.unwrap().success());
            times.push(start.elapsed().as_secs_f64());
            let binary = target.join("release").join(format!("{package}{}", std::env::consts::EXE_SUFFIX));
            size = std::fs::metadata(binary).unwrap().len();
        }
        let _ = std::fs::remove_dir_all(&target);
        let all: Vec<String> = times.iter().map(|time| format!("{time:.0}")).collect();
        let (time, size) = (median(&mut times), size as f64 / (1024.0 * 1024.0));
        println!("{name:20} {time:>9.0} {size:>11.1} {:>8}   {}", crates.len(), all.join(" "));
    }
}

/// The share by which something may get worse before `compare` fails. Runs differ by a few percent.
const WORSE: f64 = 0.10;

/// Measures the Kido bots of two builds in turns and fails if the newer ones are clearly worse.
async fn compare(before: &str, runs: usize) {
    let builds = ["", before];
    let (events, messages) = Data::new().events(EVENTS);
    let mut worse = false;
    let mut judge = |what: &str, unit: &str, mut now: Vec<f64>, mut before: Vec<f64>| {
        let (now, before) = (median(&mut now), median(&mut before));
        let change = now / before - 1.0;
        worse |= change > WORSE;
        println!("{what:28} {before:>9.2} {now:>9.2} {unit:12} {:>+6.1}%", change * 100.0);
    };
    println!("{:28} {:>9} {:>9}", "", "before", "now");
    for (title, handle, expected) in
        [("every event handled", "all", EVENTS), ("only messages handled", "messages", messages)]
    {
        let mut cpu = [Vec::new(), Vec::new()];
        for _ in 0..runs {
            for (build, cpu) in builds.iter().zip(&mut cpu) {
                let mut frames = Frames::new(Compression::ZlibStream);
                let env = [("BENCH_HANDLE", handle), ("BENCH_EXPECTED", &expected.to_string())];
                let bot = bot("Kido", "events-kido", Compression::ZlibStream);
                let mut session = bot.start_from(build, &mut frames, &env).await;
                session.line("ready").await;
                let mut bytes = Vec::new();
                events.iter().for_each(|(kind, data)| frames.event(kind, data, &mut bytes));
                session.send.send(bytes).await.unwrap();
                cpu.push(session.line("done").await[0] as f64 / EVENTS as f64);
                session.stop().await;
            }
        }
        let [now, before] = cpu;
        judge(title, "µs CPU/event", now, before);
    }
    for (title, env) in [("cache", &[][..]), ("cache, whole members", &[("BENCH_WHOLE", "1")][..])] {
        let bot = Bot { env, ..bot("Kido", "cache-kido", Compression::ZlibStream) };
        let (now, before) = (fill_cache(&bot, "").await, fill_cache(&bot, before).await);
        judge(title, "MiB", vec![now.heap], vec![before.heap]);
        for (what, (now, before)) in ["read a guild", "read a member"].iter().zip(now.reads.iter().zip(&before.reads)) {
            judge(what, "ns", vec![*now as f64], vec![*before as f64]);
        }
    }
    if worse {
        eprintln!("something is more than {:.0}% worse than before", WORSE * 100.0);
        std::process::exit(1);
    }
}

#[tokio::main]
async fn main() {
    let mut arguments = std::env::args().skip(1);
    let what = arguments.next().unwrap_or_default();
    if what == "compare" {
        let before = arguments.next().expect("the folder with the older bots");
        let runs = arguments.next().map_or(5, |runs| runs.parse().expect("the number of runs"));
        return compare(&before, runs).await;
    }
    let runs = arguments.next().map_or(5, |runs| runs.parse().expect("the number of runs"));
    match what.as_str() {
        "events" => events(runs).await,
        "cache" => cache().await,
        "ping" => ping(runs).await,
        "build" => build(runs).await,
        _ => eprintln!("usage: bench-runner <events|cache|ping|build> [runs], or compare <folder> [runs]"),
    }
}
