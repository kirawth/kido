//! Scripts in the console.

#![cfg(feature = "eval")]
#![allow(clippy::unwrap_used, reason = "a failure here is a failed test")]

mod support;

use std::time::{Duration, Instant};

use gyo::{Gyo, Outcome};
use kido_test::Reply;
use serde_json::json;
use support::*;

impl Console {
    /// Runs a script and returns what is in the code block.
    async fn eval(&mut self, code: &str) -> String {
        let reply = self.say(&format!("!gyo {code}")).await;
        let (block, _) = text(&reply).rsplit_once("\n```\n").unwrap();
        block.split_once('\n').unwrap().1.to_owned()
    }
}

#[tokio::test]
async fn scripts_show_their_value_and_what_they_print() {
    let mut console = console(Gyo::builder()).await;
    assert_eq!(console.eval("1 + 1").await, "2");
    assert_eq!(console.eval("eval \"a\" + 'b'").await, "ab");
    assert_eq!(console.eval("```rhai\nlet x = #{ a: [1, 2.5], b: () };\nx\n```").await, "{ a: [1, 2.5], b: null }");
    assert_eq!(console.eval("print(\"one\"); print(2); [3]").await, "one\n2\n[3]");
    assert_eq!(console.eval("print(\"only this\")").await, "only this");
    assert_eq!(console.eval("let quiet = 1;").await, "()");
    assert!(console.eval("|x| x + 1").await.starts_with("<function "));

    assert!(console.eval("print(1); throw \"broken\"").await.contains("1\nRuntime error: broken"));
    assert!(console.eval("let = 1").await.contains("line 1"));
    assert!(console.eval("missing").await.contains("Variable not found: missing"));
    assert!(console.logged().ends_with(&[("run", Outcome::Failed)]));
    console.bot.stop().await;
}

#[tokio::test]
async fn variables_and_functions_are_kept_for_each_owner() {
    let mut console = console(Gyo::builder().owner(30)).await;
    console.eval("let a = 5; let list = [1]; fn double(x) { x * 2 }").await;
    assert_eq!(console.eval("list.push(double(a)); list").await, "[1, 10]");
    assert_eq!(console.eval("last.len() + list.len()").await, "4");
    assert_eq!(console.eval("let f = |x| x + a; f.call(1)").await, "6");
    assert_eq!(console.eval("f.call(2)").await, "7");
    // An error does not undo what came before it.
    console.eval("a = 6; throw 1").await;
    assert_eq!(console.eval("a").await, "6");
    // Names of the console cannot be changed for good.
    console.eval("client = 1; let ctx = 1;").await;
    assert_eq!(console.eval("client.id").await, kido_test::APPLICATION_ID.to_string());

    console.write("30", "!gyo a").await;
    assert!(text(&console.reply().await).contains("Variable not found"));
    console.eval("reset").await;
    assert!(console.eval("a").await.contains("Variable not found"));
    assert!(console.eval("double(1)").await.contains("Function not found"));
    console.eval("let a = 5;").await;
    assert!(console.eval("retain off").await.starts_with("Off"));
    console.eval("let a = 5;").await;
    assert!(console.eval("a").await.contains("Variable not found"));
    assert!(console.eval("retain").await.starts_with("Off"));
    assert!(console.eval("retain maybe").await.contains("Use `retain on`"));
    assert!(console.eval("retain on").await.starts_with("On"));
    console.bot.stop().await;
}

#[tokio::test]
async fn scripts_reach_the_bot() {
    let mut console = console(Gyo::builder().constant("answer", 42_i64).engine(|engine| {
        engine.register_fn("later", |number: i64| {
            tokio::runtime::Handle::current().block_on(async move {
                tokio::time::sleep(Duration::from_millis(5)).await;
                number + 1
            })
        });
    }))
    .await;
    assert_eq!(console.eval("later(answer)").await, "43");
    assert_eq!(console.eval("ctx.user_id + \" \" + ctx.guild_id").await, "7 50");
    assert_eq!(console.eval("ctx.message.content").await, "!gyo ctx.message.content");
    assert_eq!(console.eval("client.shards()[0].status").await, "connected");
    assert_eq!(console.eval("client.commands()").await, "[]");
    assert_eq!(console.eval("cache.stats()").await, "{}");
    assert_eq!(console.eval("cache.get(\"guilds\", 5)").await, "()");
    assert_eq!(console.eval("cache.list(\"members\", \"5\")").await, "[]");
    assert!(console.eval("cache.get(\"guilds\", \"x\")").await.contains("this is not an ID"));

    let rest = &console.bot.discord.rest;
    rest.always("GET", "/users/8", Reply::json(json!({ "username": "mia", "id": "8" })));
    rest.always("GET", "/users/9", Reply::status(404).body(json!({ "code": 10013, "message": "Unknown User" })));
    rest.always("DELETE", "/channels/4", Reply::status(204));
    assert_eq!(console.eval("rest.get(\"/users/8\").username").await, "mia");
    assert!(console.eval("rest.get(\"/users/9\")").await.contains("Unknown User"));
    let caught = "let result = 1; try { rest.get(\"/users/9\") } catch { result = 2 } result";
    assert_eq!(console.eval(caught).await, "2");
    assert_eq!(console.eval("rest.delete(\"/channels/4\")").await, "()");
    console.eval("rest.get(\"/guilds/50/members\", #{ limit: 5 })").await;
    assert_eq!(console.bot.discord.rest.take("GET", "/guilds/50/members").await.query, "limit=5");
    console.eval("rest.patch(\"/guilds/50\", #{ name: \"x\", list: [1, ()] })").await;
    let sent = console.bot.discord.rest.take("PATCH", "/guilds/50").await.json();
    assert_eq!(sent, json!({ "name": "x", "list": [1, null] }));
    console.bot.stop().await;
}

#[tokio::test]
async fn scripts_never_show_the_token() {
    let mut console = console(Gyo::builder()).await;
    assert_eq!(console.eval("\"test.\" + \"token\"").await, "[redacted]");
    assert_eq!(
        console.eval("print(\"test.\" + \"token\"); throw \"test.\" + \"token\"").await.matches("[redacted]").count(),
        2
    );
    console.bot.stop().await;
}

#[tokio::test]
async fn scripts_cannot_run_forever() {
    let mut console = console(Gyo::builder().eval_timeout(Duration::from_millis(700))).await;
    for code in ["loop {}", "sleep(60)", "sleep(60.0)", "try { loop {} } catch { loop {} }", "fn f() { loop {} } f()"] {
        let started = Instant::now();
        let reply = console.say(&format!("!gyo {code}")).await;
        assert!(
            text(&reply).contains("The script was stopped.") && text(&reply).contains("stopped after 700 ms"),
            "{reply}"
        );
        assert!(started.elapsed() < Duration::from_secs(2), "{code}");
    }
    assert_eq!(console.logged().last(), Some(&("run", Outcome::TimedOut)));
    let slow = json!({ "id": "1" });
    let reply = Reply::json(slow).after(Duration::from_secs(20));
    console.bot.discord.rest.always("GET", "/users/8", reply);
    assert!(console.eval("rest.get(\"/users/8\")").await.contains("The script was stopped."));
    console.bot.stop().await;
}

#[tokio::test]
async fn scripts_cannot_use_up_everything() {
    let mut console = console(Gyo::builder().eval_timeout(Duration::from_secs(20))).await;
    for (code, error) in [
        ("fn f(x) { f(x + 1) } f(0)", "Stack overflow"),
        ("let s = \"xxxxxxxx\"; loop { s += s; }", "Length of string too large"),
        ("let a = [1, 2]; loop { a += a; }", "Size of array/BLOB too large"),
        ("import \"Cargo\" as c;", "Module not found"),
    ] {
        let shown = console.eval(code).await;
        assert!(shown.contains(error), "{code}: {shown}");
    }
    let nested = format!("{}1{}", "(".repeat(5000), ")".repeat(5000));
    let reply = console.eval(&nested).await;
    assert!(reply.contains("exceeds"), "{reply}");
    // Deep values and values that contain themselves are neither shown whole nor kept.
    console.eval("let deep = []; for i in 0..3000 { deep = [deep]; } 1").await;
    assert!(console.eval("deep").await.contains("Variable not found"));
    console.eval("let me = #{}; let get = || me; me.own = get; me.list = [1]; 1").await;
    assert_eq!(console.eval("1 + 1").await, "2");
    console.bot.stop().await;
}
