//! The help command.

mod support;

use kido::cache::{Caching, InMemory};
use kido::help::{self, Help, HelpContent, HelpTexts};
use kido::prelude::*;
use kido::switches::{Place, Switches};
use serde_json::{Value, json};
use support::*;

macro_rules! commands {
    ($($(#[$meta:meta])* $name:ident;)*) => {$(
        #[derive(Command)]
        $(#[$meta])*
        struct $name;

        impl<S: State> Run<S> for $name {
            async fn run(self, _: Context<S>) -> kido::Result {
                Ok(())
            }
        }
    )*};
}

commands! {
    /// Play a song
    #[command(category = "Music", prefix, aliases("p"))]
    Play;
    /// Stop the music
    #[command(category = "Music")]
    Stop;
    /// Show secrets
    #[command(hidden)]
    Secret;
    /// Restart the bot
    Restart;
    /// Only in direct messages
    #[command(contexts(BotDm))]
    Private;
    /// Open a ticket
    Open;
    /// Close a ticket
    Close;
}

/// Ban someone
#[derive(Command)]
#[command(
    prefix,
    category = "Moderation",
    aliases("b", "hammer"),
    examples("ban @mia spam"),
    long_description = "Bans someone for good.",
    permissions = Permissions::BAN_MEMBERS,
    bot_permissions = Permissions::BAN_MEMBERS,
)]
struct Ban {
    /// Who to ban
    user: User,
    /// Why
    reason: Option<String>,
}

impl<S: State> Run<S> for Ban {
    async fn run(self, _: Context<S>) -> kido::Result {
        drop((self.user, self.reason));
        Ok(())
    }
}

/// Everything about tickets
#[derive(Command)]
#[command(category = "Support")]
enum Ticket {
    Open(Open),
    Close(Close),
}

fn bot() -> kido::client::ClientBuilder<()> {
    Client::builder(token())
        .cache(Caching::new(InMemory).keep_permissions())
        .prefix("!")
        .command::<Play>()
        .command::<Stop>()
        .command::<Secret>()
        .command::<Restart>()
        .command::<Private>()
        .command::<Ban>()
        .command::<Ticket>()
}

fn by(id: &str, permissions: Permissions) -> Value {
    json!({ "user": user(id), "roles": [], "permissions": permissions.bits().to_string() })
}

/// Every text in a message, and every custom ID and value with the text next to it.
#[derive(Debug)]
struct Seen {
    text: String,
    menus: Vec<(String, Vec<String>)>,
    buttons: Vec<(String, String, bool)>,
    private: bool,
}

#[allow(clippy::indexing_slicing, clippy::unwrap_used, reason = "a failure here is a failed test")]
fn seen(message: &Value) -> Seen {
    fn walk(value: &Value, seen: &mut Seen) {
        let text = |key: &str| value[key].as_str().unwrap_or_default().to_owned();
        match value["type"].as_u64() {
            Some(10) => seen.text.push_str(&format!("{}\n", text("content"))),
            Some(3) => {
                let options = value["options"].as_array().unwrap();
                assert!((1..=25).contains(&options.len()));
                let values = options.iter().map(|option| option["value"].as_str().unwrap().to_owned());
                seen.menus.push((text("custom_id"), values.collect()));
            }
            Some(2) => seen.buttons.push((text("label"), text("custom_id"), value["disabled"] == true)),
            _ => {}
        }
        value["components"].as_array().into_iter().flatten().for_each(|inside| walk(inside, seen));
    }
    let private = message["flags"].as_u64().unwrap_or_default() & 64 != 0;
    let mut seen = Seen { text: String::new(), menus: Vec::new(), buttons: Vec::new(), private };
    walk(message, &mut seen);
    let mut ids: Vec<_> = seen.menus.iter().map(|(id, _)| id).chain(seen.buttons.iter().map(|(_, id, _)| id)).collect();
    assert!(ids.iter().all(|id| id.encode_utf16().count() <= 100), "{ids:?}");
    let all = ids.len();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), all, "{ids:?}");
    seen
}

#[allow(clippy::indexing_slicing, reason = "a failure here is a failed test")]
async fn ask<S: State>(bot: &mut Bot<S>, topic: &str, by: Value) -> Seen {
    let options = json!([{ "name": "topic", "type": 3, "value": topic }]);
    let id = bot.interaction(2, json!({ "id": "1", "name": "help", "type": 1, "options": options }), by).await;
    seen(&bot.response(&id).await["data"])
}

/// Presses a button or picks something.
#[allow(clippy::indexing_slicing, reason = "a failure here is a failed test")]
async fn press<S: State>(bot: &mut Bot<S>, custom_id: &str, values: &[&str], by: Value) -> (u64, Seen) {
    let kind = if values.is_empty() { 2 } else { 3 };
    let data = json!({ "custom_id": custom_id, "component_type": kind, "values": values });
    let id = bot.interaction(3, data, by).await;
    let response = bot.response(&id).await;
    (response["type"].as_u64().unwrap_or_default(), seen(&response["data"]))
}

#[tokio::test]
async fn commands_are_listed_by_category() {
    let mut bot = start(bot().plugin(Help::new())).await;
    let all = ask(&mut bot, "", by(MIA, Permissions::empty())).await;
    assert_eq!(
        all.text,
        "## Commands\n### Music\n`/play` Play a song\n`/stop` Stop the music\n### Support\n\
         `/ticket` Everything about tickets\n### Other\n`/restart` Restart the bot\n"
    );
    assert!(all.private);
    assert!(all.buttons.is_empty());
    let [(categories, names), (commands, _)] = &all.menus[..] else { panic!("{all:?}") };
    assert_eq!(names, &["gMusic", "gSupport", "g"]);

    // Those who may ban see one more.
    let all = ask(&mut bot, "", by(MIA, Permissions::BAN_MEMBERS)).await;
    assert!(all.text.contains("### Moderation\n`/ban` Ban someone\n"), "{}", all.text);

    let (kind, music) = press(&mut bot, categories, &["gMusic"], by(MIA, Permissions::empty())).await;
    assert_eq!((kind, &*music.text), (7, "## Music\n`/play` Play a song\n`/stop` Stop the music\n"));
    let (_, other) = press(&mut bot, categories, &["g"], by(MIA, Permissions::empty())).await;
    assert_eq!(other.text, "## Other\n`/restart` Restart the bot\n");

    let (_, ticket) = press(&mut bot, commands, &["cticket"], by(MIA, Permissions::empty())).await;
    assert_eq!(
        ticket.text,
        "## /ticket\nEverything about tickets\n### Subcommands\n`/ticket open` Open a ticket\n\
         `/ticket close` Close a ticket\n"
    );
    let (_, back, _) = &ticket.buttons[0];
    let (_, support) = press(&mut bot, back, &[], by(MIA, Permissions::empty())).await;
    assert_eq!(support.text, "## Support\n`/ticket` Everything about tickets\n");

    // Nobody gets to see more by making up a custom ID.
    for hidden in ["csecret", "cban", "cprivate", "cnothing", "", "🦀"] {
        let (_, all) = press(&mut bot, commands, &[hidden], by(MIA, Permissions::empty())).await;
        assert!(all.text.starts_with("## Commands"), "{hidden}: {}", all.text);
    }
    bot.stop().await;
}

#[tokio::test]
async fn a_command_has_a_page() {
    let mut bot = start(bot().plugin(Help::new().color(0xFF_D2_3F))).await;
    let ban = "## /ban\nBans someone for good.\n### Usage\n`/ban <user> [reason]`\n`!ban <user> [reason]`\n\
        ### Options\n`user` Who to ban\n`reason` Why\n### Examples\n`/ban @mia spam`\n### Other names\n`!b`\n`!hammer`\n\
        ### You need\nban members\n### The bot needs\nban members\n";
    for topic in ["ban", "/BAN", "b"] {
        assert_eq!(ask(&mut bot, topic, by(MIA, Permissions::ADMINISTRATOR)).await.text, ban, "{topic}");
    }
    assert!(ask(&mut bot, "ticket open", by(MIA, Permissions::empty())).await.text.contains("`/ticket open`"));
    assert!(ask(&mut bot, "music", by(MIA, Permissions::empty())).await.text.starts_with("## Music"));
    let found = ask(&mut bot, "ticket", by(MIA, Permissions::empty())).await;
    assert!(found.text.starts_with("## /ticket"));

    let found = ask(&mut bot, "a ticket", by(MIA, Permissions::empty())).await;
    assert_eq!(found.text, "## a ticket\n`/ticket open` Open a ticket\n`/ticket close` Close a ticket\n");
    let found = ask(&mut bot, "**::%%**", by(MIA, Permissions::empty())).await;
    assert_eq!(found.text, "## \\*\\*::%%\\*\\*\nNo command fits this.\n");
    assert!(found.menus.is_empty());

    let typed = json!([{ "name": "topic", "type": 3, "value": "ti", "focused": true }]);
    let data = json!({ "id": "1", "name": "help", "type": 1, "options": typed });
    let id = bot.interaction(4, data, by(MIA, Permissions::empty())).await;
    let choices = bot.response(&id).await["data"]["choices"].clone();
    let names: Vec<_> = choices.as_array().unwrap().iter().map(|choice| choice["value"].as_str().unwrap()).collect();
    assert_eq!(names, ["ticket", "ticket open", "ticket close"]);
    bot.stop().await;
}

#[tokio::test]
async fn others_get_an_answer_of_their_own() {
    let mut bot = start(bot().plugin(Help::new())).await;
    let guild = json!({
        "id": GUILD, "owner_id": OWNER, "channels": [{ "id": CHANNEL, "type": 0 }],
        "roles": [{ "id": GUILD, "name": "everyone", "permissions": "0" }],
    });
    bot.gateway.dispatch("GUILD_CREATE", guild).await;
    bot.say("!help play").await;
    let play = seen(&bot.sent_message().await);
    assert!(play.text.contains("`/play`\n`!play`\n### Other names\n`!p`"), "{}", play.text);
    assert!(!play.private);
    let (_, back, _) = &play.buttons[0];
    let (kind, own) = press(&mut bot, back, &[], by("9", Permissions::empty())).await;
    assert_eq!((kind, own.private), (4, true));
    let (kind, _) = press(&mut bot, back, &[], by(MIA, Permissions::empty())).await;
    assert_eq!(kind, 7);
    bot.stop().await;
}

#[tokio::test]
async fn commands_that_do_not_work_are_left_out() {
    let switches = Switches::in_memory();
    switches.turn_off("play", Place::Guild(GuildId::new(50))).await.unwrap();
    switches.turn_off("ticket", Place::Everywhere).await.unwrap();
    let help = Help::new()
        .public()
        .show_if(async |ctx, command| Ok(command.name != "restart" || ctx.client().owners().contains(&ctx.user().id)));
    let mut bot = start(bot().plugin(switches).plugin(help)).await;
    let all = ask(&mut bot, "", by(MIA, Permissions::empty())).await;
    assert_eq!(all.text, "## Commands\n### Music\n`/stop` Stop the music\n");
    assert!(!all.private);
    assert!(ask(&mut bot, "ticket open", by(MIA, Permissions::empty())).await.text.contains("No command fits"));
    assert!(ask(&mut bot, "restart", by(OWNER, Permissions::empty())).await.text.starts_with("## /restart"));
    bot.stop().await;
}

/// Zeige, was der Bot kann
#[derive(Command)]
struct Hilfe;

impl<S: State> Run<S> for Hilfe {
    async fn run(self, ctx: Context<S>) -> kido::Result {
        help::show(&ctx, "").await
    }
}

#[tokio::test]
async fn everything_can_look_different() {
    let help = Help::new()
        .without_command()
        .texts(|locale| {
            let mut texts = HelpTexts::default();
            texts.title = format!("Befehle ({})", locale.map_or("?", |locale| locale.as_str()));
            texts
        })
        .render(|page| {
            let HelpContent::All(commands) = &page.content else { return page.message() };
            CreateMessage::new().content(format!("{}: {}", page.title(), commands.len()))
        });
    let mut bot = start(Client::builder(token()).command::<Hilfe>().command::<Play>().plugin(help)).await;
    let id = bot.command("hilfe", json!([])).await;
    assert_eq!(bot.answer(&id).await, "Befehle (en-US): 2");
    bot.stop().await;
}

/// The longest texts that Discord allows
#[derive(Command)]
#[command(
    category = ":::::::::::::::::::::::::::::::::::::::::::::::::::::::::::::::::::::::::::::::::::::::::::::::::::::::::::::::::",
    long_description = "Many words, many words, many words, many words, many words, many words, many words, many words.\n\
        Many words, many words, many words, many words, many words, many words, many words, many words, many words.",
    examples("an example with many words in it, and with many more words in it, and with many more words in it")
)]
enum Crowded {
    Group(Group),
}

/// A group in a command, with a description that is as long as it may be, which is one hundred letters
#[derive(Command)]
#[command(name = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa")]
enum Group {
    Deep(Deep),
}

/// A command in a group, with a description that is as long as it may be, which is one hundred letters
#[derive(Command)]
#[command(name = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb")]
struct Deep;

impl<S: State> Run<S> for Deep {
    async fn run(self, _: Context<S>) -> kido::Result {
        Ok(())
    }
}

macro_rules! many {
    ($($name:ident)*) => {
        commands! {$(
            /// Another command, with a description that is as long as it may be, which is one hundred letters
            #[command(category = "Many")]
            $name;
        )*}
        fn many(bot: kido::client::ClientBuilder<()>) -> kido::client::ClientBuilder<()> {
            bot$(.command::<$name>())*
        }
    };
}

many!(A1 A2 A3 A4 A5 A6 A7 A8 A9 B1 B2 B3 B4 B5 B6 B7 B8 B9 C1 C2 C3 C4 C5 C6 C7 C8 C9);

#[tokio::test]
async fn long_lists_have_pages() {
    let mut bot = start(many(Client::builder(token())).command::<Crowded>().plugin(Help::new())).await;
    let mut page = ask(&mut bot, "", by(MIA, Permissions::empty())).await;
    for number in 1..=3 {
        assert!(page.text.ends_with(&format!("-# {number} / 3\n")), "{}", page.text);
        assert!(page.text.chars().count() < 4000);
        let [(_, _, first), (_, next, last)] = &page.buttons[..] else { panic!("{page:?}") };
        assert_eq!((*first, *last), (number == 1, number == 3));
        let next = next.clone();
        (_, page) = press(&mut bot, &next, &[], by(MIA, Permissions::empty())).await;
    }
    // There is no fourth page, whatever the custom ID says.
    assert!(page.text.ends_with("-# 3 / 3\n"));

    let (categories, names) = &page.menus[0];
    let (_, crowded) = press(&mut bot, categories, &[&names[0]], by(MIA, Permissions::empty())).await;
    assert!(crowded.text.contains("`/crowded`"), "{}", crowded.text);
    let deep = format!("crowded {} {}", "a".repeat(32), "b".repeat(32));
    let deep = ask(&mut bot, &deep, by(MIA, Permissions::empty())).await;
    assert!(deep.text.starts_with("## /crowded aaa"), "{}", deep.text);
    let (_, back, _) = &deep.buttons[0];
    let (_, crowded) = press(&mut bot, back, &[], by(MIA, Permissions::empty())).await;
    assert!(crowded.text.contains("`/crowded`"), "{}", crowded.text);
    let long = ask(&mut bot, &"c:%🦀".repeat(40), by(MIA, Permissions::empty())).await;
    assert!(long.text.contains("No command fits"), "{}", long.text);
    bot.stop().await;
}
