//! Events, errors, middleware, observers and shutdown.

#![allow(clippy::panic, reason = "some code panics on purpose")]

mod support;

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::time::Duration;

use kido::cache::{Caching, InMemory, Policy, Projection};
use kido::client::{ClientBuilder, ErrorContext};
use kido::plugin::Plugin;
use kido::prelude::*;
use serde_json::json;
use support::*;
use tokio::sync::mpsc;

type Log = mpsc::UnboundedSender<String>;

#[tokio::test]
async fn several_handlers_share_an_event_and_a_slow_one_blocks_nothing() {
    let (log, mut logged) = mpsc::unbounded_channel::<String>();
    let bot = Client::builder(token())
        .state::<Log>(log)
        .event(|client: Client<Log>, message: Arc<MessageCreate>| async move {
            tokio::time::sleep(Duration::from_millis(300)).await;
            Ok(client.state().send(format!("slow {}", message.content))?)
        })
        .event(|client: Client<Log>, message: Arc<MessageCreate>| async move {
            Ok(client.state().send(format!("fast {}", message.content))?)
        });
    let mut bot = start(bot).await;
    bot.say("one").await;
    bot.say("two").await;
    let mut seen = Vec::new();
    for _ in 0..4 {
        seen.push(logged.recv().await.unwrap());
    }
    seen[..2].sort();
    seen[2..].sort();
    assert_eq!(seen, ["fast one", "fast two", "slow one", "slow two"]);

    // Stopping waits for handlers.
    bot.say("three").await;
    assert_eq!(logged.recv().await.unwrap(), "fast three");
    bot.stop().await;
    assert_eq!(logged.recv().await.unwrap(), "slow three");
}

#[tokio::test]
async fn asks_only_for_the_intents_handlers_need() {
    let discord = kido_test::FakeDiscord::start().await;
    let bot = Client::builder(token())
        .event(|_, _: Arc<GuildMemberAdd>| async { Ok(()) })
        .intents(Intents::GUILDS)
        .api_url(discord.rest.url());
    let running = bot.start().await.unwrap();
    let mut gateway = discord.gateway.accept().await;
    gateway.hello(Duration::from_secs(40)).await;
    let identify = gateway.expect(2).await;
    assert_eq!(identify["d"]["intents"], (Intents::GUILDS | Intents::GUILD_MEMBERS).bits());
    drop(running);
}

/// Fail in different ways
#[derive(Command)]
struct Fail {
    /// How
    how: String,
}

impl<S: State> Run<S> for Fail {
    async fn run(self, _: Context<S>) -> kido::Result {
        match self.how.as_str() {
            "panic" => panic!("a secret detail"),
            _ => Err("a secret detail".into()),
        }
    }
}

#[tokio::test]
async fn errors_and_panics_are_reported_without_details() {
    let mut bot = start(Client::builder(token()).command::<Fail>()).await;
    for how in ["panic", "error"] {
        let id = bot.command("fail", json!([{ "name": "how", "type": 3, "value": how }])).await;
        let answer = bot.answer(&id).await;
        assert!(answer.starts_with("Something went wrong. Error code: `ERR-"), "{answer}");
        assert!(!answer.contains("secret"));
    }
    bot.stop().await;
}

#[tokio::test]
async fn the_error_hook_gets_everything() {
    let (log, mut logged) = mpsc::unbounded_channel::<String>();
    let bot = Client::builder(token())
        .state(log)
        .command::<Fail>()
        .event(|_, _: Arc<MessageCreate>| async { Err("event".into()) })
        .on_error(|ctx: ErrorContext<Log>, error| async move {
            let _ = ctx.client.state().send(format!("{} {} {error}", ctx.name, ctx.context.is_some()));
        });
    let mut bot = start(bot).await;
    bot.command("fail", json!([{ "name": "how", "type": 3, "value": "panic" }])).await;
    assert_eq!(logged.recv().await.unwrap(), "fail true the handler panicked: a secret detail");
    bot.command("fail", json!([])).await;
    assert_eq!(logged.recv().await.unwrap(), "fail true the option `how` is missing");
    bot.say("hi").await;
    assert_eq!(logged.recv().await.unwrap(), "MESSAGE_CREATE false event");
    bot.stop().await;
}

/// Delete everything
#[derive(Command)]
#[command(middleware = (GuildOnly, RequirePermissions<{ Permissions::BAN_MEMBERS.bits() }>, OwnerOnly, Cooldown<60>))]
struct Guarded;

type Guards = (GuildOnly, RequirePermissions<{ Permissions::BAN_MEMBERS.bits() }>, OwnerOnly, Cooldown<60>);

impl<S: State> Run<S> for Guarded {
    async fn run(self, ctx: Context<S, Guards>) -> kido::Result {
        let (guild, permissions, (), ()) = ctx.middleware();
        ctx.reply(format!("{guild} {}", permissions.bits())).await?;
        Ok(())
    }
}

#[tokio::test]
async fn built_in_middleware_refuses_and_explains() {
    static OUTCOMES: AtomicU32 = AtomicU32::new(0);
    let bot = Client::builder(token()).command::<Guarded>().observe_middleware(|info| {
        assert!(info.handler == "guarded");
        OUTCOMES.fetch_add(1, Ordering::Relaxed);
    });
    let mut bot = start(bot).await;
    let data = json!({ "id": "1", "name": "guarded", "type": 1 });
    let mut by = member(MIA);
    let id = bot.interaction(2, data.clone(), by.clone()).await;
    let refusal = bot.response(&id).await;
    assert_eq!(refusal["data"]["content"], "You need these permissions: ban members.");
    assert_eq!(refusal["data"]["flags"], 64);

    by["permissions"] = "4".into();
    let id = bot.interaction(2, data.clone(), by).await;
    assert_eq!(bot.answer(&id).await, "Only the owner of this bot can do that.");

    let mut owner = member(OWNER);
    owner["permissions"] = "4".into();
    let id = bot.interaction(2, data.clone(), owner.clone()).await;
    assert_eq!(bot.answer(&id).await, "50 4");
    let id = bot.interaction(2, data, owner).await;
    assert_eq!(bot.answer(&id).await, "Try again in 60 seconds.");
    bot.stop().await;
    assert_eq!(OUTCOMES.load(Ordering::Relaxed), 2 + 3 + 4 + 4);
}

#[tokio::test]
async fn mistakes_in_the_setup_are_listed_before_connecting() {
    let result = Client::builder(" ").command::<Fail>().command::<Fail>().prefix("").state(5).start().await;
    let error = result.err().unwrap().to_string();
    for part in ["`state` has to be called before", "token is empty", "prefix is empty"] {
        assert!(error.contains(part), "{error}");
    }
}

#[tokio::test]
async fn hooks_and_observers_run() {
    let (log, mut logged) = mpsc::unbounded_channel::<String>();
    let (events, requests, stop) = (log.clone(), log.clone(), log.clone());
    let bot = Client::builder(token())
        .on_start(move |client: Client| async move { Ok(log.send(format!("start {}", client.application_id()))?) })
        .on_stop(move |_| async move { Ok(stop.send("stop".into())?) })
        .observe_events(move |event| drop(events.send(format!("event {}", event.name))))
        .observe_requests(move |request| drop(requests.send(format!("request {}", request.route))));
    let mut bot = start(bot).await;
    bot.gateway.dispatch("SOMETHING_NEW", json!({ "a": 1 })).await;
    let mut seen = Vec::new();
    while seen.last().is_none_or(|line| line != "event SOMETHING_NEW") {
        seen.push(logged.recv().await.unwrap());
    }
    bot.stop().await;
    seen.extend(std::iter::from_fn(|| logged.try_recv().ok()));
    for line in ["request /applications/@me", "request /gateway/bot", "event READY", "stop"] {
        assert!(seen.iter().any(|seen| seen == line), "{line} is not in {seen:?}");
    }
    assert!(seen.contains(&format!("start {}", kido_test::APPLICATION_ID)));
}

/// Counts messages in a value that its handlers share.
struct Counter;

struct Count(AtomicUsize);

impl<S: State> Plugin<S> for Counter {
    fn install(self, bot: ClientBuilder<S>) -> ClientBuilder<S> {
        assert_eq!(bot.token(), token());
        bot.extension(Count(AtomicUsize::new(0))).event(|client: Client<S>, _: Arc<MessageCreate>| async move {
            let count = client.extension::<Count>().ok_or("the extension is missing")?;
            let number = count.0.fetch_add(1, Ordering::Relaxed) + 1;
            client.http().create_message(ChannelId::new(60), format!("{number} {:?}", client.prefixes())).await?;
            if number == 2 {
                client.stopping().await;
                client.http().create_message(ChannelId::new(60), "goodbye").await?;
            }
            Ok(())
        })
    }
}

#[tokio::test]
async fn a_plugin_shares_values_between_its_handlers() {
    let mut bot = start(Client::builder(token()).plugin(Counter).prefix("!")).await;
    assert!(bot.running.client().extension::<String>().is_none());
    bot.say("a").await;
    assert_eq!(bot.sent_message().await["content"], "1 [\"!\"]");
    bot.say("b").await;
    assert_eq!(bot.sent_message().await["content"], "2 [\"!\"]");
    bot.quiet("POST", "/messages").await;
    bot.running.client().stop();
    assert_eq!(bot.sent_message().await["content"], "goodbye");
    bot.stop().await;

    let twice = Client::builder(token()).plugin(Counter).plugin(Counter).start().await;
    assert!(twice.err().unwrap().to_string().contains("Count` was added twice"));
}

#[tokio::test]
async fn commands_can_be_registered_again() {
    let bot = start(Client::builder(token()).command::<Fail>()).await;
    let global = format!("/applications/{}/commands", kido_test::APPLICATION_ID);
    bot.discord.rest.take("PUT", &global).await;
    bot.running.client().register_commands(None).await.unwrap();
    assert_eq!(bot.discord.rest.take("PUT", &global).await.json()[0]["name"], "fail");
    bot.running.client().register_commands(Some(GuildId::new(50))).await.unwrap();
    let guild = format!("/applications/{}/guilds/50/commands", kido_test::APPLICATION_ID);
    assert_eq!(bot.discord.rest.take("PUT", &guild).await.json()[0]["name"], "fail");
    bot.stop().await;
}

/// Something that cannot be made from a user.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct Broken;

impl Projection for Broken {
    type Of = User;

    fn project(_: &User) -> Self {
        panic!("on purpose")
    }
}

#[tokio::test]
async fn a_panic_outside_of_a_handler_does_not_stop_the_events() {
    let (log, mut logged) = mpsc::unbounded_channel::<String>();
    let bot = Client::builder(token())
        .state::<Log>(log)
        .cache(Caching::new(InMemory).keep::<Broken>(Policy::new()))
        .event(|_, message: Arc<MessageCreate>| {
            // This runs before there is a future.
            assert_ne!(message.content, "one", "on purpose");
            async { Ok(()) }
        })
        .event(|client: Client<Log>, message: Arc<MessageCreate>| async move {
            Ok(client.state().send(message.content.clone())?)
        });
    let mut bot = start(bot).await;
    let _collector = bot.running.client().collect_messages(Duration::from_secs(60), |_| panic!("on purpose"));
    for text in ["one", "two"] {
        bot.say(text).await;
        assert_eq!(logged.recv().await.unwrap(), text);
    }
    bot.stop().await;
}

#[derive(Debug, PartialEq)]
struct Premium(bool);

#[derive(Debug, PartialEq)]
struct Module(&'static str);

/// Refuses everything that is for paying servers.
struct NoPremium;

impl<S: State> Middleware<S> for NoPremium {
    type Output = ();

    async fn call(ctx: &BaseContext<S>) -> kido::Result<Flow> {
        let premium = ctx.command().and_then(|command| command.data()) == Some(&Premium(true));
        if premium { ctx.deny("This is for paying servers.").await } else { Ok(Flow::Continue(())) }
    }
}

/// Play music
#[derive(Command)]
#[command(category = "Fun", data = Module("music"), data = Premium(false), permissions = Permissions::CONNECT)]
enum Music {
    Start(StartMusic),
    Effects(Effects),
}

/// Start a song
///
/// The song plays
/// until it is over.
#[derive(Command)]
#[command(name = "start", examples("music start aurora", "music start"))]
struct StartMusic {
    /// Which one
    song: Option<String>,
}

/// Change the sound
#[derive(Command)]
#[command(data = Premium(true), hidden, category = "Sound")]
enum Effects {
    Bass(Bass),
}

/// More bass
#[derive(Command)]
struct Bass;

impl<S: State> Run<S> for StartMusic {
    async fn run(self, ctx: Context<S>) -> kido::Result {
        let command = ctx.command().ok_or("no command")?;
        ctx.reply(format!("{:?} {:?} {:?}", self.song, command.data::<Module>(), command.data::<String>())).await?;
        Ok(())
    }
}

impl<S: State> Run<S> for Bass {
    async fn run(self, _: Context<S>) -> kido::Result {
        Ok(())
    }
}

#[tokio::test]
async fn commands_carry_data_and_texts() {
    let mut bot =
        start(Client::builder(token()).middleware::<NoPremium>().command::<Music>().command::<Guarded>()).await;
    let client = bot.running.client().clone();
    let commands = client.commands();
    assert_eq!(commands.iter().map(|command| &*command.name).collect::<Vec<_>>(), ["guarded", "music"]);
    let (song, effects) = (&commands[1].subcommands[0], &commands[1].subcommands[1]);
    assert_eq!(
        (&*song.name, &*song.description, &*song.usage()),
        ("music start", "Start a song", "music start [song]")
    );
    assert_eq!(song.long_description, Some("The song plays\nuntil it is over."));
    assert_eq!((song.category, song.examples.len(), song.hidden), (Some("Fun"), 2, false));
    assert_eq!(song.permissions, Some(Permissions::CONNECT));
    let bass = &effects.subcommands[0];
    assert_eq!((&*bass.name, bass.category, bass.hidden), ("music effects bass", Some("Sound"), true));
    assert_eq!((bass.data(), bass.data()), (Some(&Premium(true)), Some(&Module("music"))));

    let id = bot.command("music", json!([{ "name": "start", "type": 1 }])).await;
    assert_eq!(bot.answer(&id).await, "None Some(Module(\"music\")) None");
    let effects = json!([{ "name": "effects", "type": 2, "options": [{ "name": "bass", "type": 1 }] }]);
    let id = bot.command("music", effects).await;
    assert_eq!(bot.answer(&id).await, "This is for paying servers.");
    bot.stop().await;
}
