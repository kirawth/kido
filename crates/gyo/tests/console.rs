//! The whole console against a fake Discord.

#![allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "a failure here is a failed test")]

mod support;

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gyo::{Gyo, GyoBuilder, Mode, Outcome, Output, RedisAdapter, SqlAdapter};
use kido::prelude::*;
use kido_test::{FakeDiscord, Reply};
use serde_json::{Value, json};
use support::*;

fn lines(count: usize) -> Mode {
    Mode::new("lines", "Many lines", move |_| async move {
        let lines: Vec<_> = (0..count).map(|line| format!("line {line} {}", ".".repeat(80))).collect();
        Ok(Output::code(lines.join("\n")))
    })
}

fn echo() -> Mode {
    Mode::new("echo", "Repeat the input", |ctx| async move { Ok(Output::code(ctx.input())) }).alias("ec")
}

fn value(value: Value) -> Mode {
    Mode::new("value", "A value", move |_| {
        let value = value.clone();
        async move { Ok(Output::value(value)) }
    })
}

#[tokio::test]
async fn the_owner_gets_a_reply_and_nobody_else_does() {
    let mut console = console(Gyo::builder().mode(echo()).warn_others(false)).await;
    let id = console.write(OWNER, "!gyo echo hello \"x y\" --z").await;
    let reply = console.reply().await;
    assert!(text(&reply).starts_with("```\nhello \"x y\" --z\n```\n-# ✅ echo · "), "{reply}");
    assert_eq!(reply["message_reference"]["message_id"], id.as_str());
    assert_eq!(reply["allowed_mentions"]["parse"], json!([]));
    assert!(text(&console.say(&format!("<@{}> g ec hi", kido_test::APPLICATION_ID)).await).contains("\nhi\n"));

    for content in ["!gyo echo hello", "!g", "!gyo"] {
        console.write(MIA, content).await;
    }
    console.write(OWNER, "!gyoecho").await;
    console.write(OWNER, "hello !gyo").await;
    console.nothing_was_sent().await;
    let log = console.log.lock().unwrap().clone();
    let refused: Vec<_> = log.iter().filter(|entry| entry.outcome == Outcome::Denied).collect();
    assert_eq!(refused.len(), 3);
    assert_eq!((refused[0].action, refused[0].user), ("denied", MIA.parse().unwrap()));
    let run = log.iter().find(|entry| entry.outcome == Outcome::Ok).unwrap();
    assert_eq!((run.action, run.mode.as_deref(), run.input_length), ("run", Some("echo"), "hello \"x y\" --z".len()));
    assert!(run.session.is_some() && run.duration.is_some());
    console.bot.stop().await;
}

#[tokio::test]
async fn listens_to_the_prefix_of_the_server() {
    let (bot, log) = bot(Gyo::builder().mode(echo()));
    let bot = start(bot.prefixes(async |_, guild| Ok(guild.map(|_| "hey bot ".to_owned())))).await;
    let mut console = Console { bot, log, next: 5000 };
    assert!(text(&console.say("hey bot gyo echo hi").await).contains("\nhi\n"));
    assert!(text(&console.say("!g echo hi").await).contains("\nhi\n"), "the usual one still works");
    console.write(OWNER, "hey you gyo echo hi").await;
    console.nothing_was_sent().await;
    console.bot.stop().await;
}

#[tokio::test]
async fn nobody_gets_in_when_the_owner_is_unknown() {
    let discord = FakeDiscord::start().await;
    let (bot, log) = bot(Gyo::builder().mode(echo()).warn_others(false));
    let mut console = Console { bot: start_with(discord, bot).await, log, next: 5000 };
    console.bot.discord.rest.always("GET", "/applications/@me", Reply::status(403));
    console.write(OWNER, "!gyo echo 1").await;
    console.write(OWNER, "!gyo echo 2").await;
    console.nothing_was_sent().await;
    assert_eq!(console.logged(), [("denied", Outcome::Denied), ("denied", Outcome::Denied)]);
    // The second message must not have caused a second question.
    let asked = console.bot.discord.rest.received("GET", "/applications/@me").len();
    assert!(asked <= 2, "{asked}");
    console.bot.stop().await;
}

/// A bot whose application belongs to a team, which user 21 owns.
async fn owned_by_team(gyo: GyoBuilder) -> Console {
    let discord = FakeDiscord::start().await;
    let member = |id: &str, role: &str, state: u8| json!({ "user": user(id), "role": role, "membership_state": state, "team_id": "3" });
    let members = json!([
        member("21", "", 2),
        member("22", "admin", 2),
        member("23", "developer", 2),
        member("24", "read_only", 2),
        member("25", "admin", 1),
        member("26", "something_new", 2),
    ]);
    discord.rest.always(
        "GET",
        "/applications/@me",
        Reply::json(json!({
            "id": kido_test::APPLICATION_ID.to_string(), "name": "kido", "owner": user("20"),
            "team": { "id": "3", "name": "team", "owner_user_id": "21", "members": members, "icon": null },
        })),
    );
    let (bot, log) = bot(gyo.mode(echo()).warn_others(false));
    Console { bot: start_with(discord, bot).await, log, next: 5000 }
}

#[tokio::test]
async fn the_team_decides_who_owns_the_application() {
    let mut console = owned_by_team(Gyo::builder().owner(UserId::new(30))).await;
    for id in ["21", "22", "23", "30"] {
        console.write(id, "!gyo echo in").await;
        assert!(text(&console.reply().await).contains("\nin\n"), "{id}");
    }
    for id in ["20", "24", "25", "26", "3", GUILD, "99"] {
        console.write(id, "!gyo echo in").await;
    }
    console.nothing_was_sent().await;
    console.bot.stop().await;
}

#[tokio::test]
async fn team_members_can_be_left_out() {
    let mut console = owned_by_team(Gyo::builder().team_members(false).owner(UserId::new(30))).await;
    for id in ["21", "30"] {
        console.write(id, "!gyo echo in").await;
        assert!(text(&console.reply().await).contains("\nin\n"), "{id}");
    }
    for id in ["20", "22", "23", "24", "25", "26", "3"] {
        console.write(id, "!gyo echo in").await;
    }
    console.nothing_was_sent().await;
    console.bot.stop().await;
}

// Tests cannot set environment variables without unsafe code, so these use some that Cargo sets.
#[tokio::test]
async fn owners_come_from_the_environment() {
    let owner = env!("CARGO_PKG_VERSION_MAJOR");
    let gyo = Gyo::builder()
        .mode(echo())
        .owners_from_env("CARGO_PKG_VERSION_MAJOR")
        .owners_from_env("GYO_NOT_SET")
        .warn_others(false);
    let mut console = console(gyo).await;
    console.write(owner, "!gyo echo in").await;
    assert!(text(&console.reply().await).contains("\nin\n"));
    console.write("99", "!gyo echo in").await;
    console.nothing_was_sent().await;
    console.bot.stop().await;
}

#[tokio::test]
async fn a_bot_with_unreadable_owners_does_not_start() {
    let (bot, _) = bot(Gyo::builder().owners_from_env("CARGO_PKG_NAME"));
    let error = bot.run().await.expect_err("the name is not an ID").to_string();
    assert!(error.contains("`CARGO_PKG_NAME` needs the IDs"), "{error}");
}

#[cfg(feature = "config")]
#[tokio::test]
async fn settings_come_from_a_file() {
    let load = |text: &str| {
        let path = std::env::temp_dir().join(format!("gyo-{}.toml", std::process::id()));
        std::fs::write(&path, text).unwrap();
        kido::config::Config::load(path).unwrap()
    };
    let file = load("[gyo]\nowners = [\"30\"]\napplication_owners = false\nwarn_others = false\nprefixes = [\"?\"]");
    let mut console = console(Gyo::builder().mode(echo()).config(&file)).await;
    console.write("30", "?gyo echo in").await;
    assert!(text(&console.reply().await).contains("\nin\n"));
    console.write(OWNER, "?gyo echo in").await;
    console.nothing_was_sent().await;
    console.bot.stop().await;

    let (bot, _) = bot(Gyo::builder().config(&load("[gyo]\nowner = \"30\"")));
    let error = bot.run().await.expect_err("it is called `owners`").to_string();
    assert!(error.contains("[gyo]: unknown field `owner`"), "{error}");
}

#[tokio::test]
async fn application_owners_can_be_left_out() {
    let mut console =
        console(Gyo::builder().mode(echo()).application_owners(false).owner(UserId::new(30)).warn_others(false)).await;
    console.write(OWNER, "!gyo echo 1").await;
    console.nothing_was_sent().await;
    console.write("30", "!gyo echo 1").await;
    console.reply().await;
    console.bot.stop().await;
}

#[tokio::test]
async fn bots_and_webhooks_are_ignored() {
    let mut console = console(Gyo::builder().mode(echo())).await;
    let mut by_bot = message("90", OWNER, "!gyo echo 1");
    by_bot["author"]["bot"] = true.into();
    let mut by_webhook = message("91", OWNER, "!gyo echo 1");
    by_webhook["webhook_id"] = OWNER.into();
    for message in [by_bot, by_webhook] {
        console.bot.gateway.dispatch("MESSAGE_CREATE", message).await;
    }
    console.nothing_was_sent().await;
    console.bot.stop().await;
}

#[tokio::test]
async fn owners_are_checked_on_every_control_and_form() {
    let mut console =
        console(Gyo::builder().mode(lines(200)).slash_command().owner(UserId::new(30)).warn_others(false)).await;
    let reply = console.say("!gyo lines").await;
    let ids: Vec<_> =
        controls(&reply).iter().map(|control| control["custom_id"].as_str().unwrap().to_owned()).collect();
    assert!(ids.len() > 8);
    let session = ids[0].rsplit_once(':').unwrap().0.to_owned();
    for id in &ids {
        console.use_by(MIA, id, Value::Null).await;
    }
    let field = json!([{ "type": 18, "component": { "type": 4, "custom_id": "code", "value": "1" } }]);
    for form in [format!("{session}:edit"), format!("{session}:send"), "gyo:new:lines:true".to_owned()] {
        console.bot.interaction(5, json!({ "custom_id": form, "components": field }), member(MIA)).await;
    }
    console.bot.command("gyo", json!([])).await;
    console.nothing_was_sent().await;

    // Another owner is told, but cannot use them either.
    let id = console.use_by("30", &control(&reply, "delete"), Value::Null).await;
    let answer = console.bot.response(&id).await;
    assert_eq!(answer["data"]["content"], "These controls belong to someone else.");
    assert_eq!(answer["data"]["flags"], 64);
    console.nothing_was_sent().await;
    console.bot.stop().await;
}

#[tokio::test]
async fn others_are_told_that_they_are_not_owners() {
    const WARNING: &str = "⚠️ Only the owners of this bot can use this.";
    let mut console = console(Gyo::builder().mode(echo())).await;
    let id = console.write(MIA, "!gyo echo 1").await;
    let warning = console.reply().await;
    assert_eq!((text(&warning), &warning["message_reference"]["message_id"]), (WARNING, &json!(id)));
    assert_eq!(warning["allowed_mentions"], json!({ "parse": [], "replied_user": false }));

    // Only the user sees the answer to a control, so that one always comes.
    let reply = console.say("!gyo echo 1").await;
    for _ in 0..2 {
        let id = console.use_by(MIA, &control(&reply, "delete"), Value::Null).await;
        let answer = console.bot.response(&id).await;
        assert_eq!((&answer["data"]["content"], &answer["data"]["flags"]), (&json!(WARNING), &json!(64)));
    }

    // Nobody can make the bot flood a channel, but someone else still gets an answer.
    console.write(MIA, "!gyo echo 1").await;
    console.nothing_was_sent().await;
    console.write("99", "!gyo echo 1").await;
    assert_eq!(text(&console.reply().await), WARNING);
    console.bot.stop().await;
}

#[tokio::test]
async fn pages_can_be_turned() {
    let mut console = console(Gyo::builder().mode(lines(100))).await;
    let first = console.say("!gyo lines").await;
    assert!(text(&first).contains("line 0 ") && text(&first).contains("page 1/5"), "{first}");
    assert!(text(&first).chars().count() <= 2000);
    let second = console.press(&first, "next").await["data"].clone();
    assert!(!text(&second).contains("line 0 ") && text(&second).contains("page 2/5"));
    let last = console.press(&second, "last").await["data"].clone();
    assert!(text(&last).contains("line 99 "));
    let form = console.press(&last, "page").await;
    assert_eq!((&form["type"], &form["data"]["title"]), (&json!(9), &json!("Go to page")));
    let id = console.submit(form["data"]["custom_id"].as_str().unwrap(), json!({ "page": "3" })).await;
    assert!(text(&console.bot.response(&id).await["data"]).contains("page 3/5"));
    let id = console.submit(form["data"]["custom_id"].as_str().unwrap(), json!({ "page": "x" })).await;
    assert_eq!(console.bot.answer(&id).await, "That is not a number.");
    let first = console.press(&last, "first").await["data"].clone();
    assert!(text(&first).contains("line 0 "));
    console.bot.stop().await;
}

#[tokio::test]
async fn it_runs_again_and_shows_what_changed() {
    let count = Mutex::new(0);
    let counter = Mode::new("count", "Count", move |_| {
        *count.lock().unwrap() += 1;
        let text = format!("run\nnumber {}", count.lock().unwrap());
        async move { Ok(Output::code(text)) }
    });
    let mut console = console(Gyo::builder().mode(counter).mode(echo())).await;
    let reply = console.say("!gyo count").await;
    assert_eq!(console.press(&reply, "rerun").await["type"], 6);
    let again = console.edited().await;
    assert!(text(&again).contains("number 2"), "{again}");
    let difference = console.press(&again, "diff").await;
    assert_eq!(difference["data"]["content"], "```diff\n  run\n- number 1\n+ number 2\n```\n-# +1 −1");
    assert_eq!(difference["data"]["flags"], 64);

    let reply = console.say("!gyo echo a\nb").await;
    let form = console.press(&reply, "edit").await;
    assert_eq!(form["data"]["components"][0]["component"]["value"], "a\nb");
    let id = console.submit(form["data"]["custom_id"].as_str().unwrap(), json!({ "code": "--new code" })).await;
    assert_eq!(console.bot.response(&id).await["type"], 6);
    assert!(text(&console.edited().await).contains("\n--new code\n"));
    console.bot.stop().await;
}

#[tokio::test]
async fn output_can_be_saved_copied_kept_and_deleted() {
    let mut console = console(Gyo::builder().mode(echo())).await;
    let id = console.write(OWNER, "!gyo echo some ``` text").await;
    let reply = console.reply().await;
    assert_eq!(text(&reply).matches("```").count(), 2, "{reply}");
    let raw = console.press(&reply, "raw").await;
    assert_eq!((&raw["data"]["content"], &raw["data"]["flags"]), (&json!("some ``` text"), &json!(64)));

    let click = console.use_by(OWNER, &control(&reply, "file"), Value::Null).await;
    let file = console.bot.discord.rest.take("POST", &format!("/interactions/{click}/token{click}/callback")).await;
    let body = String::from_utf8_lossy(&file.body).into_owned();
    assert!(body.contains("gyo-echo.txt") && body.contains("some ``` text"));

    let kept = console.press(&reply, "keep").await["data"].clone();
    assert!(text(&kept).ends_with("· kept"));
    console.press(&reply, "delete").await;
    console.bot.discord.rest.take("DELETE", "/messages/1").await;
    console.bot.discord.rest.take("DELETE", &format!("/messages/{id}")).await;

    let answer = console.press(&reply, "rerun").await;
    assert_eq!(answer["data"]["content"], "This session has ended. Run it again.");
    let closed = console.press(&reply, "close").await;
    assert_eq!((&closed["type"], &closed["data"]["components"]), (&json!(7), &json!([])));
    console.press(&reply, "delete").await;
    console.bot.discord.rest.take("DELETE", "/messages/70").await;
    console.bot.stop().await;
}

#[tokio::test]
async fn editing_and_deleting_the_message_changes_the_reply() {
    let mut console = console(Gyo::builder().mode(echo())).await;
    let id = console.write(OWNER, "!gyo echo one").await;
    console.reply().await;
    let mut edited = message(&id, OWNER, "!gyo echo one");
    // Discord sends this for a preview of a link, too.
    console.bot.gateway.dispatch("MESSAGE_UPDATE", edited.clone()).await;
    console.nothing_was_sent().await;
    edited["content"] = "!gyo echo two".into();
    console.bot.gateway.dispatch("MESSAGE_UPDATE", edited).await;
    assert!(text(&console.edited().await).contains("\ntwo\n"));
    console.bot.gateway.dispatch("MESSAGE_DELETE", json!({ "id": id, "channel_id": CHANNEL })).await;
    console.bot.discord.rest.take("DELETE", "/messages/1").await;
    assert_eq!(console.logged(), [("run", Outcome::Ok), ("edit", Outcome::Ok), ("delete", Outcome::Ok)]);
    console.bot.stop().await;
}

#[tokio::test]
async fn values_can_be_looked_into() {
    let users: Vec<_> = (0..50).map(|id| json!({ "id": id, "tags": { "a": { "b": { "c": 1 } } } })).collect();
    let mut console = console(Gyo::builder().mode(value(json!({ "users": users, "name": "x" })))).await;
    let reply = console.say("!gyo value --depth=0").await;
    assert!(text(&reply).contains(r#"{ name: "x", users: [… 50 items] }"#), "{reply}");
    let users = console.pick(&reply, "open", "k1").await;
    assert!(text(&users).contains("result › users"));
    let menu = controls(&users).into_iter().find(|control| control["custom_id"].as_str().unwrap().ends_with(":open"));
    assert_eq!(menu.unwrap()["options"].as_array().unwrap().len(), 24);
    let more = console.pick(&users, "open", "next").await;
    let one = console.pick(&more, "open", "k30").await;
    assert!(text(&one).contains("{ id: 30, tags: {… 1 key} }"), "{one}");
    let deep = console.pick(&one, "depth", "4").await;
    assert!(text(&deep).contains("tags: { a: { b: { c: 1 } } }"), "{deep}");
    let back = console.press(&deep, "back").await["data"].clone();
    assert!(text(&back).contains("result › users") && !text(&back).contains("› 30"));
    let home = console.press(&deep, "home").await["data"].clone();
    assert!(!text(&home).contains("result ›"));
    let id = console.use_by(OWNER, &control(&home, "open"), json!(["k999"])).await;
    assert_eq!(console.bot.answer(&id).await, "That is no longer there.");
    console.bot.stop().await;
}

#[tokio::test]
async fn secrets_are_hidden_everywhere() {
    let mode = value(json!({ SECRET: { "inner": SECRET }, "text": format!("{}{SECRET}", "x".repeat(90)) }));
    let fail = Mode::new("fail", "Fail", |_| async { Err(format!("wrong password {SECRET}").into()) });
    let named = Mode::new(SECRET, SECRET, |_| async { Ok(Output::code("x").status(SECRET).language(SECRET)) });
    let gyo = Gyo::builder().mode(mode).mode(echo()).mode(fail).mode(named).slash_command();
    let mut console = console(gyo.confirm("has a secret", |_, input| input.contains("risky"))).await;
    let mut seen = Vec::new();
    let first = console.say("!gyo value").await;
    let opened = console.pick(&first, "open", "k0").await;
    assert!(text(&opened).contains("› [redacted]") && text(&opened).contains("inner"), "{opened}");
    seen.extend([first.clone(), opened]);
    seen.push(console.press(&first, "raw").await);
    for input in ["!gyo fail", &format!("!gyo {SECRET}"), "!gyo help", &format!("!gyo help {SECRET}")] {
        seen.push(console.say(input).await);
    }
    // In every form, and next to a place where the text is cut.
    let encoded = "Y29ycmVjdC1ob3JzZS1iYXR0ZXJ5 636f72726563742d686f7273652d62617474657279";
    seen.push(console.say(&format!("!gyo echo {} {SECRET} {encoded}", "y".repeat(1835))).await);
    let echoed = console.say(&format!("!gyo echo {SECRET} {encoded} test.token")).await;
    assert!(text(&echoed).contains("\n[redacted] [redacted] [redacted] [redacted]\n"), "{echoed}");
    // The form would show the code, so it stays empty. Running it again still works.
    let form = console.press(&echoed, "edit").await;
    assert_eq!(form["data"]["components"][0]["component"].get("value"), None);
    seen.push(form);
    console.press(&echoed, "rerun").await;
    seen.push(console.edited().await);
    let question = console.say(&format!("!gyo echo {}{SECRET} risky", "z".repeat(1490))).await;
    assert!(text(&question).contains("**This input has a secret.**"));
    console.press(&question, "confirm").await;
    seen.extend([question, console.edited().await]);

    let focused = json!([{ "name": "mode", "type": 3, "value": "", "focused": true }]);
    let data = json!({ "id": "1", "name": "gyo", "type": 1, "options": focused });
    let id = console.bot.interaction(4, data, member(OWNER)).await;
    let choices = console.bot.response(&id).await;
    assert!(choices["data"]["choices"].as_array().unwrap().iter().any(|choice| choice["value"] == "echo"));
    seen.push(choices);
    for message in seen {
        let message = message.to_string();
        for part in ["correct", "horse", "battery", "Y29y", "636f"] {
            assert!(!message.contains(part), "{part} in {message}");
        }
    }
    console.bot.stop().await;
}

#[tokio::test]
async fn risky_input_waits_for_a_confirmation() {
    let gyo = Gyo::builder().mode(echo()).confirm("looks odd", |mode, input| mode == "echo" && input.contains("odd"));
    let mut console = console(gyo).await;
    let question = console.say("!gyo echo odd").await;
    assert!(text(&question).starts_with("⚠️ **This input looks odd.** Run it?"), "{question}");
    // Without a control for it, running it again is not a way around the question.
    let rerun = control(&question, "confirm").replace(":confirm", ":rerun");
    let id = console.use_by(OWNER, &rerun, Value::Null).await;
    assert_eq!(console.bot.response(&id).await["type"], 6);
    assert!(text(&console.edited().await).starts_with("⚠️"));
    console.press(&question, "confirm").await;
    let done = console.edited().await;
    assert!(text(&done).contains("\nodd\n"));
    // An old question cannot be answered a second time.
    let id = console.use_by(OWNER, &control(&question, "confirm"), Value::Null).await;
    assert_eq!(console.bot.response(&id).await["type"], 6);
    assert_eq!(text(&console.edited().await), text(&done));

    let question = console.say("!gyo echo odd").await;
    let cancelled = console.press(&question, "cancel").await;
    assert_eq!(cancelled["data"]["content"], "-# ✖️ cancelled · echo");
    assert!(text(&console.say("!gyo echo --yes odd").await).contains("\nodd\n"));
    assert!(text(&console.say("!gyo cache clear").await).contains("clears cached data"));
    assert!(text(&console.say("!gyo cmd sync").await).contains("uploads commands to Discord"));
    console.bot.stop().await;
}

#[tokio::test]
async fn the_slash_command_opens_a_form() {
    let gyo = Gyo::builder().mode(echo()).slash_command();
    let mut console = console(gyo).await;
    let options = json!([{ "name": "mode", "type": 3, "value": "echo" }]);
    let data = json!({ "id": "1", "name": "gyo", "type": 1, "options": options });
    let id = console.bot.interaction(2, data, member(OWNER)).await;
    let form = console.bot.response(&id).await;
    assert_eq!((&form["type"], &form["data"]["title"]), (&json!(9), &json!("Gyo · echo")));
    let custom_id = form["data"]["custom_id"].as_str().unwrap().to_owned();
    let id = console.submit(&custom_id, json!({ "code": "from the form" })).await;
    let response = console.bot.response(&id).await;
    assert_eq!((&response["type"], &response["data"]["flags"]), (&json!(5), &json!(64)));
    let path = format!("/webhooks/{}/token{id}/messages/@original", kido_test::APPLICATION_ID);
    let shown = console.bot.discord.rest.take("PATCH", &path).await.json();
    assert!(text(&shown).contains("\nfrom the form\n"));
    // It is private, so it has to be changed through the newest interaction.
    let click = console.use_by(OWNER, &control(&shown, "rerun"), Value::Null).await;
    assert_eq!(console.bot.response(&click).await["type"], 6);
    let path = format!("/webhooks/{}/token{click}/messages/@original", kido_test::APPLICATION_ID);
    console.bot.discord.rest.take("PATCH", &path).await;
    console.bot.stop().await;
}

#[tokio::test]
async fn a_panic_does_not_leave_a_reply_that_runs_forever() {
    #[allow(clippy::panic, reason = "it is what this test is about")]
    let broken = Mode::new("broken", "Panic", |_| async { panic!("on purpose") });
    #[allow(clippy::panic, reason = "it is what this test is about")]
    let broken_later = Mode::new("later", "Panic while it is shown", |ctx| async move {
        let calls = AtomicU32::new(0);
        let render =
            move || if calls.fetch_add(1, Ordering::Relaxed) == 0 { "fine".into() } else { panic!("on purpose") };
        let live = ctx.live(render).await;
        live.update();
        live.stopped().await;
        Ok(Output::code("stopped"))
    });
    let mut console = console(Gyo::builder().mode(broken).mode(broken_later).mode(echo())).await;
    assert!(text(&console.say("!gyo broken").await).contains("the mode panicked"));
    console.say("!gyo later").await;
    console.edited_to("the mode panicked").await;
    assert!(text(&console.say("!gyo echo fine").await).contains("fine"));
    console.bot.stop().await;
}

#[tokio::test]
async fn live_output_can_be_paused_and_stopped() {
    let live = Mode::new("live", "Count", |ctx| async move {
        let count = Arc::new(Mutex::new(0));
        let shown = count.clone();
        let live = ctx.live(move || format!("count {} {SECRET}", shown.lock().unwrap())).await;
        loop {
            tokio::select! {
                () = live.stopped() => return Ok(Output::code("the end")),
                () = tokio::time::sleep(Duration::from_millis(20)) => {}
            }
            *count.lock().unwrap() += 1;
            live.update();
        }
    });
    let mut console = console(Gyo::builder().mode(live)).await;
    let reply = console.say("!gyo live").await;
    assert!(text(&reply).contains("count 0 [redacted]") && text(&reply).contains("⏳"), "{reply}");
    let started = std::time::Instant::now();
    console.edited().await;
    console.edited().await;
    assert!(started.elapsed() > Duration::from_millis(1100), "edits come too fast");
    let paused = console.press(&reply, "pause").await["data"].clone();
    assert!(text(&paused).contains("⏸️"));
    console.press(&paused, "resume").await;
    console.press(&reply, "stop").await;
    let end = console.edited_to("the end").await;
    assert!(text(&end).contains("❌ live"), "{end}");
    assert_eq!(console.logged().last(), Some(&("run", Outcome::Stopped)));
    console.bot.stop().await;
}

#[tokio::test]
async fn stopping_the_bot_ends_what_runs() {
    let wait = Mode::new("wait", "Wait", |ctx| async move {
        ctx.live(|| "waiting".to_owned()).await.stopped().await;
        Ok(Output::code("left"))
    });
    let mut console = console(Gyo::builder().mode(wait)).await;
    console.say("!gyo wait").await;
    let started = std::time::Instant::now();
    console.bot.running.client().stop();
    assert!(text(&console.edited().await).contains("left"));
    console.bot.stop().await;
    assert!(started.elapsed() < Duration::from_secs(3));
}

struct Store;

impl SqlAdapter for Store {
    async fn query(&self, query: &str) -> kido::Result<Value> {
        match query {
            "fail" => Err("no such table".into()),
            "none" => Ok(json!([])),
            _ => Ok(json!([{ "id": 1, "name": "Mia" }, { "id": 2, "name": null }])),
        }
    }
}

impl RedisAdapter for Store {
    async fn command(&self, words: Vec<String>) -> kido::Result<Value> {
        Ok(json!(words))
    }
}

#[tokio::test]
async fn databases_can_be_asked() {
    let mut console = console(Gyo::builder().sql(Store).redis(Store)).await;
    let rows = console.say("!gyo sql select 1").await;
    assert!(text(&rows).contains("id  name\n──  ────\n1   Mia\n2   NULL"), "{rows}");
    assert!(text(&rows).contains("2 rows"));
    assert!(text(&console.say("!gyo sql fail").await).contains("no such table"));
    assert!(text(&console.say("!gyo sql none").await).contains("(no rows)"));
    assert!(text(&console.say("!gyo sql DELETE FROM users").await).contains("runs DELETE without WHERE"));
    assert!(text(&console.say("!gyo redis set a \"b c\"").await).contains(r#"["set", "a", "b c"]"#));
    console.bot.stop().await;

    let mut console = self::console(Gyo::builder()).await;
    assert!(text(&console.say("!gyo sql select 1").await).contains("gyo::SqlAdapter"));
    console.bot.stop().await;
}

#[tokio::test]
async fn the_built_in_modes_tell_about_the_bot() {
    let mut console = console(Gyo::builder().slash_command()).await;
    let summary = console.say("!gyo").await;
    assert!(
        text(&summary).contains(concat!("**Gyo** `", env!("CARGO_PKG_VERSION"), "`"))
            && text(&summary).contains("1 shard"),
        "{summary}"
    );
    assert!(text(&console.say("!gyo shards").await).contains("connected"));
    let help = console.say("!gyo help").await;
    for mode in ["shards", "events, tail", "rest", "cache", "cat", "curl", "middlewares, mw"] {
        assert!(text(&help).contains(mode), "{mode} in {help}");
    }
    assert!(text(&console.say("!gyo help cat").await).contains("Usage: cat"));
    assert!(text(&console.say("!gyo cmd").await).contains("gyo"));
    assert!(text(&console.say("!gyo cache").await).contains("no cache"));
    let rest = console.say("!gyo rest").await;
    assert!(text(&rest).contains("/channels/{channel_id}/messages"), "{rest}");
    assert!(text(&console.say("!gyo rest --errors").await).contains("No requests yet"));
    assert!(text(&console.say("!gyo mw").await).contains("No middleware ran yet"));

    let sync = console.say("!gyo --yes cmd sync 50").await;
    assert!(text(&sync).contains("```"), "{sync}");
    console.bot.stop().await;
}

#[tokio::test]
async fn events_are_shown_while_they_arrive() {
    let mut console = console(Gyo::builder()).await;
    let reply = console.say("!gyo events --guild=50 guild_role_delete typing_start").await;
    assert!(text(&reply).contains("Waiting for GUILD_ROLE_DELETE, TYPING_START"), "{reply}");
    for guild in ["50", "51"] {
        let data = json!({ "guild_id": guild, "role_id": "4" });
        console.bot.gateway.dispatch("GUILD_ROLE_DELETE", data).await;
    }
    let shown = console.edited_to("GUILD_ROLE_DELETE ·").await;
    assert!(text(&shown).contains("#0 GUILD_ROLE_DELETE · guild 50") && !text(&shown).contains("guild 51"), "{shown}");
    console.press(&reply, "stop").await;
    let end = console.edited_to("count").await;
    assert!(text(&end).contains("GUILD_ROLE_DELETE  1"), "{end}");
    console.bot.stop().await;
}

#[tokio::test]
async fn files_and_folders_can_be_read() {
    let mut console = console(Gyo::builder().folder(env!("CARGO_MANIFEST_DIR"))).await;
    let file = console.say("!gyo cat Cargo.toml:1-2").await;
    assert!(text(&file).contains("[package]\nname = \"gyo\"") && !text(&file).contains("description"), "{file}");
    assert!(text(&console.say("!gyo ls src").await).contains("handlers.rs"));
    assert!(text(&console.say("!gyo cat missing.txt").await).contains("❌"));
    console.bot.stop().await;
}

#[tokio::test]
async fn names_that_cannot_work_are_reported_at_the_start() {
    for name in ["", "Two Words", "-x", "a:b"] {
        let mode = Mode::new(name, "Broken", |_| async { Ok(Output::code("")) });
        let (bot, _) = bot(Gyo::builder().mode(mode));
        let discord = FakeDiscord::start().await;
        let error = bot.api_url(discord.rest.url()).start().await.unwrap_err();
        assert!(error.to_string().contains(&format!("the gyo mode `{name}`")), "{error}");
    }
}
