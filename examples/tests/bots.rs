//! Runs the larger examples against a fake Discord.

#![allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "a failure here is a failed test")]
#![allow(dead_code, reason = "the examples have a `main` that is not used here")]

#[path = "../src/bin/moderation.rs"]
mod moderation;
#[path = "../../crates/kido/tests/support/mod.rs"]
mod support;
#[path = "../src/bin/tickets.rs"]
mod tickets;

use kido_test::{FakeDiscord, Reply};
use serde_json::{Value, json};
use support::*;

#[tokio::test]
async fn a_ticket_is_opened_and_closed() {
    let mut bot = start(tickets::bot(token())).await;
    let id = bot.command("ticket-panel", json!([])).await;
    let panel = bot.sent_message().await;
    assert_eq!(panel["components"][0]["components"][2]["components"][0]["custom_id"], "ticket:open");
    assert_eq!(bot.answer(&id).await, "The panel is up.");

    let id = bot.click("ticket:open").await;
    assert_eq!(bot.response(&id).await["data"]["custom_id"], "ticket:new");
    let input = |kind: u8, name: &str, value: &str| json!({ "type": 18, "component": { "type": kind, "custom_id": name, "value": value } });
    let fields =
        json!([input(21, "topic", "Payment"), input(4, "subject", "Paid twice"), input(4, "details", "Help!")]);
    bot.discord.rest.always("POST", "/channels/60/threads", Reply::json(json!({ "id": "61", "type": 12 })));
    let id = bot.interaction(5, json!({ "custom_id": "ticket:new", "components": fields }), member(MIA)).await;
    assert_eq!(bot.response(&id).await["type"], 5);
    let thread = bot.discord.rest.take("POST", "/channels/60/threads").await.json();
    assert_eq!(thread, json!({ "name": "Paid twice", "type": 12, "invitable": false }));
    let message = bot.discord.rest.take("POST", "/channels/61/messages").await.json();
    assert!(message.to_string().contains("Payment · <@8>") && message.to_string().contains("ticket:close:8"));
    let answer = bot.discord.rest.take("PATCH", "/messages/@original").await.json();
    assert_eq!(answer["content"], "Your ticket is here: <#61>");

    let by_stranger =
        bot.interaction(3, json!({ "custom_id": "ticket:close:8", "component_type": 2 }), member("9")).await;
    assert_eq!(bot.answer(&by_stranger).await, "This is not your ticket.");
    let id = bot.click("ticket:close:8").await;
    assert_eq!(bot.answer(&id).await, "Closed by <@8>.");
    let closed = bot.discord.rest.take("PATCH", "/channels/60").await.json();
    assert_eq!(closed, json!({ "archived": true, "locked": true }));
    bot.stop().await;
}

/// A guild where user 8 has the role 1, which is above role 2.
async fn guild() -> FakeDiscord {
    let discord = FakeDiscord::start().await;
    let role = |id: &str, position: i32| json!({ "id": id, "name": id, "position": position, "permissions": "0" });
    let guild = json!({ "id": GUILD, "name": "Seireitei", "owner_id": "7", "roles": [role("1", 5), role("2", 3)] });
    discord.rest.always("GET", "/guilds/50", Reply::json(guild));
    discord.rest.always("GET", "/guilds/50/members/9", Reply::status(404).body(json!({ "code": 10007 })));
    discord
}

fn sub(name: &str, user: &str, roles: Value, mut options: Vec<Value>) -> Value {
    let option = if name == "ban" { "user" } else { "member" };
    options.push(json!({ "name": option, "type": 6, "value": user }));
    json!({
        "id": "1", "name": "mod", "type": 1, "options": [{ "name": name, "type": 1, "options": options }],
        "resolved": { "users": { user: support::user(user) }, "members": { user: { "roles": roles } } },
    })
}

#[tokio::test]
async fn moderators_can_only_act_on_lower_roles() {
    let mut bot = start_with(guild().await, moderation::bot(token())).await;
    let me = format!("/guilds/50/members/{}", bot.running.client().user_id());
    bot.discord.rest.always("GET", &me, Reply::json(json!({ "roles": ["1"] })));
    let mut moderator = member(MIA);
    moderator["roles"] = json!(["1"]);

    let reason = json!({ "name": "reason", "type": 3, "value": "spam & scams" });
    let id = bot.interaction(2, sub("ban", "9", json!([]), vec![reason.clone()]), moderator.clone()).await;
    assert_eq!(bot.answer(&id).await, "Banned <@9>: spam & scams");
    let ban = bot.discord.rest.take("PUT", "/guilds/50/bans/9").await;
    assert_eq!(ban.json(), json!({ "delete_message_seconds": 0 }));
    assert_eq!(ban.header("x-audit-log-reason"), Some("spam%20%26%20scams"));

    let id = bot.interaction(2, sub("kick", "9", json!(["2"]), vec![]), moderator.clone()).await;
    assert_eq!(bot.answer(&id).await, "Kicked <@9>: No reason given");
    let length = json!({ "name": "length", "type": 3, "value": "OneHour" });
    let id = bot.interaction(2, sub("timeout", "9", json!(["2"]), vec![length]), moderator.clone()).await;
    assert!(bot.answer(&id).await.starts_with("<@9> can write again <t:"));
    // Somebody with the same role, themselves, and the owner.
    for (user, roles) in [("9", json!(["1"])), (MIA, json!(["1"])), (OWNER, json!([]))] {
        let id = bot.interaction(2, sub("kick", user, roles, vec![]), moderator.clone()).await;
        assert_eq!(bot.answer(&id).await, "Their highest role is not below yours.");
    }
    assert_eq!(bot.discord.rest.received("DELETE", "").len(), 1);
    bot.stop().await;
}
