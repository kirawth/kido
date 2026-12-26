# Benchmarks

Small bots, each written with Kido, Twilight, Serenity and (for commands) Poise, that do the same work against a local stand-in for Discord. The numbers below are from one laptop. Run them on your own machine before you rely on them.

```sh
cd benches
cargo build --release
cargo run --release -p bench-runner -- events   # also: cache, ping, build
```

## Setup

| | |
|---|---|
| Date | 27 December 2026 |
| Machine | Intel Core i7-1185G7 (4 cores, 8 threads), 16 GB of memory, Windows 11 Pro |
| Compiler | rustc 1.100.1, `--release` with default settings |
| Versions | Kido 1.0.0, Twilight 0.18.0, Serenity 0.12.5, Poise 0.7.1 |

The events are made up in the shape that Discord sends them, from a fixed seed, so every library gets the same ones. All of them use the default Tokio runtime and the compression they ask for by default: Kido zlib, Twilight zstd, Serenity and Poise zlib for large payloads only. The bots and the runner share the machine.

Serenity and Poise run with their rate limiter off, because it otherwise sends requests to the real Discord instead of the stand-in. That does work in their favour in the `/ping` measurement: Kido and Twilight keep theirs on.

## Events through one shard

200,000 events, 649 bytes on average: 38% presences, 20% messages, 15% typing, the rest member, reaction, voice, channel and role changes. The mix is an estimate for a bot in public communities with every intent. Median of 5 runs. No bot has a cache here.

**Every event has a handler**

| | Events/s | CPU per event | Events/s of each run |
|---|---:|---:|---|
| Kido | **129,589** | 11.33 µs | 129589 135486 132696 122763 106676 |
| Twilight, no tasks | 117,005 | **8.44 µs** | 119116 118433 117005 116887 116331 |
| Twilight | 91,100 | 22.19 µs | 99721 93799 90884 88954 91100 |
| Serenity | 43,465 | 39.61 µs | 44940 41632 43132 43465 43768 |

**Only messages have a handler**

| | Events/s | CPU per event | Events/s of each run |
|---|---:|---:|---|
| Kido | **186,620** | 6.33 µs | 186620 188115 188869 185852 183721 |
| Twilight, no tasks | 169,992 | **5.86 µs** | 169992 174533 156935 173898 168115 |
| Twilight | 142,165 | 10.47 µs | 143607 136019 131853 142165 151110 |
| Serenity | 42,112 | 41.41 µs | 43608 42112 41784 41381 42751 |

"Twilight" starts a task for each event, as its template does. "Twilight, no tasks" handles events in the loop that receives them, where one slow handler holds up all others. It uses less processor time per event than Kido, which always runs handlers in tasks and reads the connection in another one.

## Memory of the cache

1,000 guilds, each with 40 channels, 20 roles, 15 emojis and 100 members, 56,659 users in total. "Heap" is what the bot has allocated after the guilds arrived, minus what it had before. One run.

| | Heap | Process |
|---|---:|---:|
| Kido, the member fields that Twilight keeps | **117.7 MiB** | **146.0 MiB** |
| Serenity | 144.6 MiB | 163.5 MiB |
| Twilight | 153.8 MiB | 172.5 MiB |
| Kido, whole members | 190.7 MiB | 223.6 MiB |

Kido is smallest when you choose the fields to keep, as [the cache guide](https://kido.h4sib.pro/docs/guides/cache) shows. **With whole members it uses the most**, because each member then has a copy of its user. The kinds of things kept are the same for all, but Serenity cannot leave out fields and has some of its own.

## From an interaction to its answer

The time from sending a `/ping` interaction to the bot until its answer arrives, one at a time. 5 runs of 3,000 each, after 200 that do not count.

| | Median | 90% | 99% | Median of each run |
|---|---:|---:|---:|---|
| Kido | **613 µs** | **856 µs** | **1,004 µs** | 588 643 615 581 653 |
| Twilight | 648 µs | 953 µs | 1,109 µs | 590 659 666 662 675 |
| Serenity | 730 µs | 1,024 µs | 1,233 µs | 714 721 710 802 717 |
| Poise | 734 µs | 1,060 µs | 1,283 µs | 722 741 734 763 719 |

Kido and Twilight are about as fast: their runs overlap. The way to Discord and back takes many times longer than any of these.

## Building a `/ping` bot

A clean release build with the sources already downloaded, one run.

| | Time | Binary | Crates |
|---|---:|---:|---:|
| Kido | **141 s** | **7.9 MiB** | **93** |
| Twilight | 166 s | 9.2 MiB | 96 |
| Serenity | 219 s | 11.1 MiB | 145 |
| Poise | 267 s | 13.1 MiB | 171 |
