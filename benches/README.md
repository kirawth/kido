# Benchmarks

Small bots that do the same work against a local stand-in for Discord: with Kido, Twilight, Serenity and Poise in Rust, with Seyfert and discord.js in JavaScript, and with discord.py in Python.

The numbers below come from a machine of GitHub, where [a public run](https://github.com/kirawth/kido/actions/workflows/benchmarks.yml) makes them again whenever something here changes. Anyone can look at its log, or measure on their own machine:

```sh
cd benches
cargo build --release
(cd other && npm ci --ignore-scripts && pip install -r requirements.txt)
cargo run --release -p bench-runner -- events   # also: cached, cache, ping, build
cargo run --release -p bench-runner -- ping 3 seyfert   # three runs of one library
```

## Setup

| | |
|---|---|
| Date | 2 January 2027 |
| Machine | A runner of GitHub Actions: Intel Xeon Platinum 8573C, 4 threads, Ubuntu |
| Compiler | rustc 1.100.1, `--release` with default settings. Node.js 24, Python 3.13 |
| Versions | Kido 4.0.0 before its release, Twilight 0.18.0, Serenity 0.12.5, Poise 0.7.1, Seyfert 6.2.1, discord.js 14.29.0, discord.py 2.7.1 |

The events are made up in the shape that Discord sends them, from a fixed seed, so every library gets the same ones. The Rust bots use the default Tokio runtime. Every library uses the compression that it asks for by default: Kido and discord.py zlib, Twilight zstd, Serenity and Poise zlib for large payloads only, Seyfert and discord.js none, which saves them work here and costs bandwidth in real life. The bots and the runner share the machine.

Serenity and Poise run with their rate limiter off, because it otherwise sends requests to the real Discord instead of the stand-in. That does work in their favour in the `/ping` measurement: the others keep theirs on.

## Events through one shard

200,000 events, 649 bytes on average: 38% presences, 20% messages, 15% typing, the rest member, reaction, voice, channel and role changes. The mix is an estimate for a bot in public communities with every intent. Median of 5 runs. No bot has a cache here.

**Every event has a handler**

| | Events/s | CPU per event | Events/s of each run |
|---|---:|---:|---|
| Kido | **150,386** | **6.89 µs** | 150120 150386 149977 151116 151428 |
| Twilight, no tasks | 140,521 | 7.12 µs | 141224 140804 140446 139753 140521 |
| Twilight | 63,667 | 23.12 µs | 63391 69404 63110 67208 63667 |
| Serenity | 37,177 | 39.25 µs | 37177 37631 35962 36103 39241 |

**Only messages have a handler**

| | Events/s | CPU per event | Events/s of each run |
|---|---:|---:|---|
| Kido | **210,548** | **4.80 µs** | 209472 210098 211133 212039 210548 |
| Twilight, no tasks | 186,888 | 5.36 µs | 186959 187093 185702 186888 186786 |
| Twilight | 117,569 | 10.99 µs | 116704 116440 117767 118560 117569 |
| Serenity | 36,976 | 39.40 µs | 39549 36976 36951 37249 36866 |

"Twilight" starts a task for each event, as its template does. "Twilight, no tasks" handles events in the loop that receives them, where one slow handler holds up all others. In Kido it does not: handlers that finish at once run right there, and the others get a task.

## Events with a full cache

Seyfert, discord.js and discord.py keep everything in memory by default, and drop events about things that are not there. So here every bot does: 1,000 guilds arrive first, as in the next part, and then the same 200,000 events about them. Every event has a handler, and Kido keeps guilds, channels, roles, emojis, users, members, presences, voice states and messages. "Process" is the memory after the guilds. Median of 5 runs.

| | Events/s | CPU per event | Process | Events/s of each run |
|---|---:|---:|---:|---|
| Kido | **127,700** | **11.00 µs** | **116.2 MiB** | 128032 127433 127088 127985 127700 |
| discord.js | 79,796 | 18.51 µs | 363.3 MiB | 79796 77649 79935 80935 77937 |
| Seyfert | 36,732 | 35.29 µs | 343.6 MiB | 36505 36730 36732 36998 37334 |
| discord.py | 14,915 | 67.04 µs | 164.5 MiB | 14758 15026 14829 14937 14915 |

discord.py keeps only the last 1,000 messages, the others all of them. Seyfert only connects with TLS, which none of the bots have here, so a line in its bot takes that out.

## Memory of the cache

1,000 guilds, each with 40 channels, 20 roles, 15 emojis and 100 members, 56,659 users in total. "Heap" is what the bot has allocated after the guilds arrived, minus what it had before. One run.

| | Heap | Process |
|---|---:|---:|
| Kido, the member fields that Twilight keeps | **69.0 MiB** | **103.1 MiB** |
| Kido, whole members | 75.1 MiB | 106.7 MiB |
| Serenity | 144.6 MiB | 163.3 MiB |
| Twilight | 151.3 MiB | 161.9 MiB |

The kinds of things kept are the same for all, but Serenity cannot leave out fields and has some of its own. [The cache guide](https://kido.h4sib.pro/docs/guides/cache) shows how to keep less.

## From an interaction to its answer

The time from sending a `/ping` interaction to the bot until its answer arrives, one at a time. 3 runs of 3,000 each, after 200 that do not count.

| | Median | 90% | 99% | Median of each run |
|---|---:|---:|---:|---|
| Kido | **105 µs** | **124 µs** | **175 µs** | 106 106 104 |
| Serenity | 135 µs | 156 µs | 228 µs | 137 136 133 |
| Poise | 138 µs | 159 µs | 219 µs | 139 137 138 |
| Twilight | 154 µs | 184 µs | 232 µs | 152 153 155 |
| discord.js | 189 µs | 294 µs | 437 µs | 191 192 186 |
| Seyfert | 419 µs | 530 µs | 883 µs | 418 417 421 |
| discord.py | 426 µs | 463 µs | 878 µs | 423 427 427 |

The way to Discord and back takes many times longer than any of these.

## Building a `/ping` bot

A clean release build with the sources already downloaded. Median of 5 runs, with Kido 2.0.0 on 27 December 2026, on a laptop with an Intel Core i7-1185G7 and Windows 11.

| | Time | Binary | Crates | Seconds of each run |
|---|---:|---:|---:|---|
| Kido | **259 s** | **8.6 MiB** | **93** | 227 259 269 253 283 |
| Poise | 368 s | 13.1 MiB | 171 | 368 325 356 389 427 |
| Serenity | 443 s | 11.1 MiB | 145 | 344 376 443 1252 477 |
| Twilight | 655 s | 9.2 MiB | 96 | 741 663 551 245 655 |

The times vary a lot with what else the machine does. Twilight's best run was faster than Kido's median, so do not read much into its place.

### What does not make it faster

- **Features for parts of the API**, such as lobbies or soundboards. Taking out 57 of the rarest requests saved 9 of the 93 seconds that Kido itself takes, and about 5% of a whole bot. That is not worth a switch for each.
- **Discord's other format for events, ETF.** Reading the same events took 2.0 µs instead of 2.5 µs in a trial, and they were 16% smaller after compression. An event costs 7 µs in all, so this would save half a microsecond, and bring a second reader for data from outside that has to be kept safe and correct.
- **Link-time optimization** makes the bot 20% smaller and not faster, for twice the time to build.

## History

Kido on the laptop above, each next to the version before it, because the machine is not always as fast.

| | CPU per event, every event handled | Cache, chosen fields | Cache, whole members | Read a guild |
|---|---:|---:|---:|---:|
| 3.0.0 | 14.4 µs | 117.8 MiB | 190.7 MiB | 424 ns |
| 4.0.0 | 8.3 µs | 69.3 MiB | 75.4 MiB | 94 ns |

## Comparing two versions of Kido

```sh
cargo build --release -p events-kido -p cache-kido -p bench-runner
cargo run --release -p bench-runner -- compare <folder with older builds of these bots>
```

This runs both in turns and fails if the newer one needs 10% more time or memory. Every pull request does it, and shows the numbers in the summary of its run.
