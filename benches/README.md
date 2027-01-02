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
| Versions | Kido 2.0.0, Twilight 0.18.0, Serenity 0.12.5, Poise 0.7.1 |

The events are made up in the shape that Discord sends them, from a fixed seed, so every library gets the same ones. All of them use the default Tokio runtime and the compression they ask for by default: Kido zlib, Twilight zstd, Serenity and Poise zlib for large payloads only. The bots and the runner share the machine, and it was not idle: other programs ran next to them, so compare the rows with each other and not with older numbers. Kido 1.0.0, measured in turns with 2.0.0, was as fast. Kido 3.0.0 was measured on 30 December 2026 while the machine was busier: events and `/ping` were about half as fast with every library, Kido stood in about the same place next to the others, and its cache had the same size. Kido 4.0.0, measured in turns with 3.0.0 on 2 January 2027, handled events as fast (50,170 and 50,346 per second, median of 11 runs), its cache had the same size, and the answer to `/ping` took 857 µs and 821 µs, which is within the differences between runs (3 each).

Serenity and Poise run with their rate limiter off, because it otherwise sends requests to the real Discord instead of the stand-in. That does work in their favour in the `/ping` measurement: Kido and Twilight keep theirs on.

## Events through one shard

200,000 events, 649 bytes on average: 38% presences, 20% messages, 15% typing, the rest member, reaction, voice, channel and role changes. The mix is an estimate for a bot in public communities with every intent. Median of 5 runs. No bot has a cache here.

**Every event has a handler**

| | Events/s | CPU per event | Events/s of each run |
|---|---:|---:|---|
| Kido | 93,998 | 16.02 µs | 95755 90950 93998 91693 98283 |
| Twilight, no tasks | **104,737** | **9.45 µs** | 104737 94847 108200 109313 71617 |
| Twilight | 61,583 | 29.61 µs | 61377 65110 63440 61583 57298 |
| Serenity | 30,011 | 57.03 µs | 27610 28079 30170 30595 30011 |

**Only messages have a handler**

| | Events/s | CPU per event | Events/s of each run |
|---|---:|---:|---|
| Kido | 137,497 | 8.75 µs | 140346 137497 136777 141665 134282 |
| Twilight, no tasks | **159,886** | **6.17 µs** | 152573 159886 158756 161162 165480 |
| Twilight | 107,936 | 13.67 µs | 107936 107004 108359 107821 109585 |
| Serenity | 28,295 | 59.30 µs | 27761 28077 29525 28295 29576 |

"Twilight" starts a task for each event, as its template does. "Twilight, no tasks" handles events in the loop that receives them, where one slow handler holds up all others. It is faster than Kido, which always runs handlers in tasks and reads the connection in another one.

## Memory of the cache

1,000 guilds, each with 40 channels, 20 roles, 15 emojis and 100 members, 56,659 users in total. "Heap" is what the bot has allocated after the guilds arrived, minus what it had before. One run.

| | Heap | Process |
|---|---:|---:|
| Kido, the member fields that Twilight keeps | **117.7 MiB** | **144.7 MiB** |
| Serenity | 144.6 MiB | 164.5 MiB |
| Twilight | 152.3 MiB | 171.3 MiB |
| Kido, whole members | 190.7 MiB | 219.2 MiB |

Kido is smallest when you choose the fields to keep, as [the cache guide](https://kido.h4sib.pro/docs/guides/cache) shows. **With whole members it uses the most**, because each member then has a copy of its user. The kinds of things kept are the same for all, but Serenity cannot leave out fields and has some of its own.

## From an interaction to its answer

The time from sending a `/ping` interaction to the bot until its answer arrives, one at a time. 5 runs of 3,000 each, after 200 that do not count.

| | Median | 90% | 99% | Median of each run |
|---|---:|---:|---:|---|
| Kido | **440 µs** | **650 µs** | **1,018 µs** | 416 539 428 421 436 |
| Twilight | 535 µs | 818 µs | 2,618 µs | 649 515 528 507 483 |
| Poise | 586 µs | 821 µs | 1,806 µs | 604 585 666 535 530 |
| Serenity | 600 µs | 783 µs | 1,348 µs | 616 612 626 602 553 |

The way to Discord and back takes many times longer than any of these.

## Building a `/ping` bot

A clean release build with the sources already downloaded. Median of 5 runs.

| | Time | Binary | Crates | Seconds of each run |
|---|---:|---:|---:|---|
| Kido | **259 s** | **8.6 MiB** | **93** | 227 259 269 253 283 |
| Poise | 368 s | 13.1 MiB | 171 | 368 325 356 389 427 |
| Serenity | 443 s | 11.1 MiB | 145 | 344 376 443 1252 477 |
| Twilight | 655 s | 9.2 MiB | 96 | 741 663 551 245 655 |

The times vary a lot with what else the machine does. Twilight's best run was faster than Kido's median, so do not read much into its place.

## Comparing two versions of Kido

```sh
cargo build --release -p events-kido -p cache-kido -p bench-runner
cargo run --release -p bench-runner -- compare <folder with older builds of these bots>
```

This runs both in turns and fails if the newer one needs 10% more time or memory.
