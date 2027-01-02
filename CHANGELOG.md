# Changelog

All crates in this repository share one version. The format follows [Keep a Changelog](https://keepachangelog.com), and versions follow [semantic versioning](https://semver.org).

## 4.0.0

What a bot with many servers and prefix commands needs. The [guide](https://kido.h4sib.pro/docs/migrating/version-4) shows what to change.

New:

- `Caching::keep_permissions` keeps the few fields that permissions depend on. `ctx.permissions()` and the checks of prefix commands then need no requests
- `#[command(data = …)]` puts values of your own on a command. `ctx.command()` and `client.commands()` read them, together with the new `category`, `examples`, `long_description` and `hidden`
- The plugin `Help` adds a help command: categories, search, pages, and a page for each command with its usage, options, examples and permissions. It leaves out what a user cannot use, and every text and the whole look can be changed
- Short ways such as `member.ban(&ctx)`, `member.timeout(..)`, `message.reply(..)`, `message.react(..)`, `channel.send(..)` and `user.dm(..)`. They take the context, the client or an `Http`
- `message.author_member()` and `message.link()`
- `kido::text` writes bold text, code, quotes, lists, headings, links and so on. `text::escape` shows what a user typed without its markup
- The plugin `Switches` switches commands off everywhere, in a server or in a channel, and remembers it in memory or Redis. `ClientBuilder::command_switch` is the hook behind it
- `ctx.can_moderate(user)`, `ctx.bot_can_moderate(user)` and `client.can_moderate(..)` compare the roles of two members, as Discord does
- `ClientBuilder::event_with_old` hands event handlers what the cache knew before: the old text of an edited or deleted message, the old channel of a voice state, and so on
- `ClientBuilder::prefixes` gives each server prefixes of its own, and `Client::forget_prefixes` applies a change at once. `gyo` listens to them too
- `mention_prefix`, `ignore_case` and `prefix_optional` for prefix commands, and `ctx.prefix()`
- `ClientBuilder::on_unknown_command` gets mistyped commands, with the names that are close
- `#[command(prefix_only)]` for commands that do not count towards the 100 slash commands of Discord
- `ClientBuilder::on_denied` words every refusal in one place. The reasons are in `Denied`, and `ctx.deny(..)` gives one of your own
- `CooldownBy` asks a rule of your own each time: limits per user, member, server, channel, role or for everyone, all at once or one by one, and none for some people
- Cooldowns can be counted in Redis with `ClientBuilder::cooldowns`, so they outlive a restart and count for all processes
- `bot_permissions = …` on commands, components and modals says what the bot itself needs
- `Run::check` decides with the options whether a command runs
- `ctx.bot_permissions()` and `client.permissions(guild, channel, user)`
- Commands that have not answered after 2 seconds show "thinking" on their own, and clicks are acknowledged. `ClientBuilder::auto_defer` or `defer = "never"` turns this off
- In debug builds, the log says when a handler ended without an answer
- `timeout = 30` on commands, components and modals stops them after this many seconds
- `Run::after` and `ClientBuilder::on_finish` run when a handler has ended, and know how it went
- `command::best_matches` finds suggestions even if letters are missing. `Settled` waits until the user stops typing, and `Remembered` keeps suggestions
- `permissions`, `contexts` and `nsfw` work on subcommands, where Kido checks them, because Discord does not
- `require = Permissions::…` on commands, components and modals checks what the user may do each time, also if the server has changed who sees the command
- Middleware that puts others together: `Any<(A, B)>` and `Not<A>`. And `HasRole`, `InChannel`, and `Alone`, which runs something only once at a time
- A tuple of middleware takes up to twelve instead of six
- `ctx.require_above(user)` stops unless both the user and the bot stand above somebody
- `client.command_changes(..)` shows what registering commands would change, and the log names what it did
- `dev_guild_if(cfg!(debug_assertions), guild)` registers commands in one server during development, and cleans it up afterwards
- `client.command_mention("ticket close")` gives a link to a slash command
- `on_other_command` handles commands that servers make while the bot runs. `ctx.options()` reads their options
- `#[command_fn]` makes a command from a function
- `kido::load!` turns a folder into a module and adds all commands, components and modals in it
- `commands![A, B]`, `components![..]` and `modals![..]` add several at once. Any function that takes and returns the builder is a plugin
- Two subcommands with the same name, and commands with too much text, no longer compile
- `owner_only` on components lets only the user click for whom they were made, and `signed` keeps others from changing the values. `ctx.sign(..)` makes such a button. Forms can be `signed` too
- `client.stash(..)` stores a value that is too large for a custom ID and gives a short key for it, in memory, in Redis or in a place of your own
- `ClientBuilder::signing_key` signs custom IDs with a secret that outlives the token
- `dialog::Confirm` asks yes or no, and `dialog::Pages` shows pages with buttons, a form to go to a page, and search
- `client.collect::<MessageReactionAdd>(..)` waits for any event, and `collect_clicks` for any button or menu. Collectors can end after a number of items or after some silence, take new time, and say why they ended
- `reply.disable()`, `CreateMessage::disabled()` and `AnyComponent::disable()` switch buttons and menus off
- `ctx.reply_long(text)` sends a text of any length, and `text::split` cuts one without breaking words, emoji or blocks of code
- `CreateMessage::check` checks the limits without sending. The limit of 6000 characters for all embeds together is checked too
- `kido-test` is a crate of its own: a Discord inside your tests, with users who type `/ban user:tom`, click, pick and fill in forms, a server that remembers what the bot did, messages compared as pictures, and a Discord that is slow or fails
- `cargo kido` is a tool for the command line: `new` makes a bot that runs, `add` writes a file with a command, button, form or event, `dev` restarts the bot when a file changes, `check` finds wrong settings at Discord, and `deploy` writes files for Docker, Compose, systemd or Fly.io
- `#[event_fn]` marks event handlers that `kido::load!` should find
- Prefix commands take flags: `!ban tom --days 7 --silent`
- Prefix commands find users, roles and channels by name. If several people fit, the user picks one
- In reply to a message, a prefix command takes its author as the user, and its files
- `Duration`, `Timestamp`, `Color`, `PartialEmoji`, `MessageLink`, `InviteCode`, `GuildId`, `WebAddress` and `CodeBlock` are option types, for slash commands too. A user types `2h30m` or `tomorrow 18:00`
- `#[derive(TextOption)]` makes an option from your own type with `FromStr`. Users see its error
- `Vec<Member>` and other lists are options: `!give @mia @tom artist`
- `aliases` on subcommands, and `shortcuts("pb")` for a subcommand without the name of its command
- `ClientBuilder::ask_missing` asks for options that were left out of a prefix command, with a menu, buttons or a form
- `text::MessageLink`, `InviteCode`, `WebhookUrl` and `custom_emojis` find links and emoji in a text
- `ClientBuilder::edited_commands` runs a prefix command again when its message is edited, and changes its answers
- `private_answers` decides what an ephemeral answer to a prefix command becomes: deleted after some time, a direct message, or behind a button that only the user can use
- `delete_answers` deletes the answers when the command is deleted, and `remove_command_messages` deletes the command once it ran
- `allow_bots` lets chosen bots and webhooks use prefix commands
- `client.spawn(name, ..)` runs work beside the handlers. Its errors go to `on_error`, and it ends with the bot
- `event_ordered` handles events with the same key in the order they came, and `event_grouped` hands over those that come within some time as one list
- `event_with_actor` also gets the entry of the audit log: who did it, and why
- `AppEvent` is an event of your own, for `client.emit(..)`, or `client.emit_everywhere(..)` in all processes of a cluster
- `GuildJoined`, `GuildLeft`, `GuildOutage`, `GuildRecovered` and `GuildsLoaded` tell a new server from one that is only loaded after a start
- The plugin `InviteTracker` finds out which invite somebody used to join
- `client.members(guild)` loads all members of a server through the gateway, finds them by name, or gets those with certain IDs
- `http.all_guild_bans(..)`, `all_messages(..)`, `all_reactions(..)` and others go through lists of any length, page by page, as a `Stream` or one by one
- The cache can keep `Ban`, `Invite` and `AutoModerationRule`
- `cache.search(..)` finds entries by any field, and `cache.scan(..)` goes through them in parts
- `client.refresh_cache::<Ban>(guild)` loads everything of a kind from Discord and repairs what differs
- `InMemory::saved_in("cache")` keeps the cache over a restart in files
- `CacheStats` counts how often something was found and how often not. `gyo cache` shows it
- Tasks for later: `client.tasks::<Unban>().after(..)` runs something in a week, also after a restart and in only one process. `ClientBuilder::every` does something each hour, day or week
- Jobs go through long lists in the background, such as a role for every member, with progress, retries and cancelling
- Settings of your own type for each server, with `client.settings::<Config>(guild)`. A change reaches all processes at once
- `Storage` is where all of this is remembered: in memory, in a file with `FileStorage`, in Redis, or in your own database
- `client.lock("import")` makes sure that only one process does something
- `Clock::manual` turns the time forward in tests
- `kido::languages!` makes a method for each text in a folder with a file per language. Names and values are checked while compiling, and each language counts in its own way. `Texts::of(&ctx)` picks the user's language, the server's, or what `ClientBuilder::language` says
- `middleware = HasSku<123>` is for what users and servers buy, and shows others the button to buy it. `ctx.has_sku(..)` and `ctx.entitlements()` ask inside a handler, and `unlock_premium` gives everything to everyone during development
- The plugin `AutoMod` finds words, links, invites, mentions, spam, repeated messages and raids, and your handler decides what to do
- `client.webhooks().send(..)` sends messages with another name and picture. It finds or makes the webhook, and repairs it if somebody deletes it
- `client.transcript(channel, 5_000)` saves a channel as a web page, and `CreateMessage::preview` shows a message in the browser before you send it
- `client.take_use("weather", limit)` limits anything, with the same counting as cooldowns
- `ClientBuilder::event_if_changed` runs a handler only if something in a projection of the cache is different
- `Redis::near` holds what was read from Redis in memory for a few seconds, and hears from other processes when it changes
- If several handlers ask Discord for the same thing at the same moment, one request is sent and all get the answer
- `request.low_priority()` lets other requests go first, for jobs that write a lot. `request.longest_wait(..)` gives up instead of waiting too long for a rate limit
- New messages are sent again if the connection or Discord fails, because Discord recognizes them by a random number. Before, the message was an error, as nobody could tell whether it arrived
- `ClientBuilder::http` sets how long requests may take, how often they are repeated, how long to wait in between, and how many may wait
- The queue of a call has `play_next`, `skip`, `skip_to`, `previous`, `history`, `shuffle`, `set_repeat` and `Track::move_to`
- `call.set_filters(..)` changes bass, treble, any frequency, speed and pitch, moves the sound around the head, and makes all songs about as loud. `call.set_fade(..)` lets one song go over into the next
- `call.play_over(..)` plays speech or an effect at the same time as the music, which gets quieter
- `call.pause_when_alone(true)` and `call.leave_when_alone(..)`, for when everybody has left
- `Source::public_url` plays from addresses that users give, and never connects to a private network
- `call.record(..)` and `call.record_mixed(..)` write what people say to files, but only of those who agreed
- `Speaker` and `Transcriber` connect programs that speak and understand speech: `call.say(..)` and `call.transcribe(..)`
- `call.start_stage(..)`, `ask_to_speak`, `speak_on_stage`, `let_speak`, `set_status` and `play_soundboard` do in one call what took a request with a body
- Questions between processes are structs: a `Question` says what comes back. `client.ask_guild(..)` runs one in the process that has a server, and also works in a bot with one process. `client.process_of(guild)` says which one that is
- `client.totals()` adds up servers, members and memory of all processes. `ShardInfo` has `guilds` and `members`
- `peers.move_shard(7, process)` moves a shard to another process by hand, without losing an event
- With interactions over HTTP and several processes, a click reaches the process whose collector waits for it
- An interaction that is recorded and sent again over HTTP is refused
- Messages and sessions in Redis are encrypted, not only signed
- `kido-lavalink` is a new crate for music through [Lavalink](https://lavalink.dev) 4: search, a queue, filters, lyrics and events. When a server goes down, its players go on at another one, and they go on while the bot restarts
- The plugin `Monitor` serves `/live` and `/ready` for health checks, `/metrics` for Prometheus, and a page with shards, processes, commands, requests, rate limits, the cache and the last errors. There is a dashboard for Grafana
- The plugin `ErrorReports` writes errors to a channel or sends them to Sentry, the same one only once in 10 minutes. `ClientBuilder::observe_errors` is the hook behind it
- Users see a code such as `ERR-7K2F` when something fails, and the log has it next to the error
- Every line in the log says which command, user, server and shard it is about. These are spans of `tracing`, also around requests, so that OpenTelemetry can show a command as a timeline
- The log warns about commands that take longer than 3 seconds, and says what took the time: checks, requests, rate limits, or what you measure with `monitor::timed`. `ClientBuilder::slow_after` changes the limit
- `client.reshard(8)` changes the number of shards while the bot runs, and every event is still handled once. `ClientBuilder::auto_reshard` does it when the bot has grown
- `ClientBuilder::keep_sessions` lets a bot with one process go on after a restart where it was. `cargo kido dev` uses it, so nothing is missed while you change the code
- `ClientBuilder::keep_calls` brings voice calls back after a restart, with their queue, place and filters. In a cluster, another process goes on with them, also after a crash. `Source::named` and `track.name()` keep the title of a song
- `kido-proxy` is a new program: one rate limit for a bot and every other program that uses the same token, in any language
- `http.raw()` can send any body, limit its wait, and return the whole answer with `answer()`. `Http::with_authorization` makes a client for another token
- `cargo kido deploy kubernetes`, and health checks in the files for Docker Compose
- Screens: a type that holds a value, draws a message from it and says what its buttons do. Kido stores it, so the buttons go on working after a restart. `ctx.show(..)`, `client.send_screen(..)` and `client.change_screen(..)`
- `ctx.try_again(form, "…")` in a modal says what is wrong, and opens the form again with everything that was typed. `ModalForm::fill` does the same by hand
- `dialog::Steps` asks with several forms in a row, for more than five inputs
- `Template` reads the JSON of a message or an export of Discohook, and fills gaps such as `{user.mention}` and `{server.name}`. Names of users can contain neither markup nor mentions. `to_discohook` writes it again
- `ClientBuilder::style` sets the color of the bot, and the color and emoji of `ctx.success(..)`, `ctx.info(..)`, `ctx.warning(..)` and `ctx.error(..)`. What Kido says itself then looks the same
- `File::open` and `File::stream` read a file while it is sent, so a large one does not have to fit into the memory. Uploads get more time by their size
- `cargo kido play` runs a bot with a pretend Discord that you use in your browser: write messages, run commands, click buttons and fill in forms as any user, without a token. `TestDiscord::window` of `kido-test` is the same page
- The plugin `Recorder` writes down the last events before an error, without names, texts, real IDs and tokens. `TestDiscord::play` sends them to a bot again

Changed:

- `@everyone` and `@here` notify nobody unless the message allows it with `AllowedMentions::all()`. `ClientBuilder::allowed_mentions` changes what applies to all messages
- `Message::mentions` holds `MentionedUser`, which has the member data that Discord sends along. It dereferences to `User`
- Prefix commands make all checks before they look anything up, and before they show "typing". Middleware for everything now also runs before the checks of permissions
- A use of a cooldown only counts if the command ran. It is given back after wrong options or another refusal
- Users who click something that nothing handles anymore are told "This menu has expired.". `ClientBuilder::answer_expired` turns this off. A custom ID that cannot be read gets the same answer, and no longer calls `on_error`
- If Discord cannot be asked about an argument of a prefix command, `on_error` is called. Before, the user got no answer
- Refusals say which permissions are missing
- `RouteInfo::Command` has the field `slash` and is `#[non_exhaustive]`
- `Handler` requires `Sync`
- `Cooldown` moved to the module `cooldown`. `middleware::Cooldown` still works

- Members from options, menus, forms and the cache have `guild_id`. The member in `Mentionable::User` has its `user`
- Middleware also runs before the suggestions for an option, which were open to everybody who sees the command. Denying shows an empty list. `BaseContext::is_autocomplete` tells the two apart, and `ClientBuilder::check_autocomplete` turns this off
- `Defer` has the variant `Never`
- `Component` has `write_id`, which the derive writes, instead of `custom_id`, which calls it
- If a word of a prefix command does not fit an optional option, it goes to the next one: in `!warn tom too loud`, `too` is not the number. Before, this was an error
- `OptionError` and `Problem` say more about a wrong option, and `OptionError` is no longer `Eq`
- A deferred prefix command shows "typing" until it answers. Before, this ended after 10 seconds
- Reading from the cache returns an `Arc` instead of a copy, and `Store` takes and returns `Arc`s
- `member.user` is an `Arc<User>`, some fields that are rarely set are in a `Box`, and `ImageHash` is no longer text inside. `ImageHash::as_str` is gone, use `to_string()`
- `Track::stop` takes a track that waits out of the queue at once. Before, it stayed in the list until its turn
- `Peers::ask` and `ClientBuilder::on_ask` take a `Question` instead of a topic and JSON, and answers have an `AskError` instead of a text. Every process is in the list now, also those that did not answer
- `Denied::Failed` has the code of the error, and its text shows it
- Processes of version 3 and 4 do not understand each other. Stop the old ones before you start the new ones

Faster:

- Prefix commands take users, members, roles and channels from the message and the cache. They only ask Discord for what is in neither. A command with `nsfw`, `permissions`, a user and a channel sent 5 requests before it ran, and sends none if the bot has `keep_permissions` and keeps channels
- Event handlers that finish at once no longer get a task of their own, only those that wait or are busy for long. An event takes 8.4 µs of CPU instead of 14.3 in the benchmark with a handler for everything
- The cache keeps each user once, however many servers they are in, and needs less for the rest: 1,000 servers with 100 whole members each take 75 MiB instead of 191. Reading a guild takes 93 ns instead of 463, because nothing is copied
- Everything the cache keeps is updated at the same time. With a store that takes time, they waited for each other
- Entries in Redis are in a compact format instead of JSON. A member takes 158 bytes instead of 754, a server 188 instead of 1,260. Reading is a little faster than JSON, writing takes 3.4 µs instead of 2.2. Entries in JSON can still be read
- Kido itself builds 4% faster
- `Redis::connect` fails at once with a clear message for a Redis Cluster or Sentinel, which cannot work

Fixed:

- Prefix commands with `nsfw` work in threads of age-restricted channels
- Prefix commands with `nsfw` work in direct messages
- `GameDirectMessage` with components can be read. Before, the event was lost
- `ClientBuilder::state` no longer forgets what was set before it: the storage, the clock, `keep_sessions`, `auto_reshard`, `slow_after`, `observe_requests` and some rules for prefixes. Hooks before it, such as `on_error`, are now an error instead of being dropped

## 3.0.0

Voice. Nothing has to be changed when you update from 2.0.

New:

- The feature `voice`: joining voice channels, with the end-to-end encryption (DAVE) that Discord requires
- A player with a queue, seeking, volume and events. It reads Opus and WAV files, and everything else through FFmpeg
- Listening, with a stream for each person
- `gyo`: the mode `voice`, with a feature of the same name

Fixed:

- When Discord closes a gateway connection with code 1000 or 1001, the session is resumed. Before, the bot began a new one and missed what happened in between

Known limits:

- Voice is tested against a voice server written for the tests, not yet with sound on Discord itself. Please report what does not work

## 2.0.0

Several processes, HTTP and OAuth2. The [guide](https://kido.h4sib.pro/docs/migrating/version-2) shows what to change.

New:

- Several processes can run one bot and share shards, sessions and rate limits through Redis (`cluster`)
- Interactions and webhook events over HTTP (`endpoint`), and bots without a gateway connection
- Logging in with Discord (`oauth2`), and a client for the operations of a user (`Http::user`)
- The last 29 REST operations: lobbies, linked roles, entitlements, invite targets and more
- Settings in a TOML file (feature `config`), also for `gyo`
- `gyo`: `--all` and `--on` run input in other processes, and `processes` lists them
- `launch_activity` in forms

Changed:

- `launch_activity` returns the ID of the instance
- Tokens in `Webhook` and `VoiceServerUpdate` are a `Secret`
- `LobbyMember` in messages is called `MessageLobbyMember`
- `RawEvent::shard` is an `Option`
- `RedisCache` is called `Redis`. The old name is deprecated

Fixed:

- Problems found before `ClientBuilder::state` was called are no longer forgotten

## 1.0.0

The first release.

- `kido`: commands, components, modals, middleware, events, collectors, prefix commands, plugins and an in-memory cache
- `kido-core`: Discord's types, a REST client for 221 of 250 operations with rate limits, and a gateway client that resumes lost connections
- `kido-redis`: the cache in Redis
- `gyo`: a developer console for the owners of a bot
