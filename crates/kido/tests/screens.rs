//! Messages that remember a value.

#![allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "a failure here is a failed test")]

mod support;

use std::sync::Arc;
use std::time::Duration;

use kido::clock::Clock;
use kido::context::ComponentContext;
use kido::model::component::{ActionRow, Button, SelectOption, StringSelect};
use kido::prelude::*;
use kido::screen::{After, Screen, ScreenId, Ui};
use kido::storage::{FileStorage, InMemoryStorage, Storage};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use support::*;

#[derive(Serialize, Deserialize)]
struct Counter {
    count: i64,
    owner: Option<UserId>,
}

#[derive(Serialize)]
enum Press {
    Add(i64),
    Pick,
    Nothing,
    Done,
}

impl<S: State> Screen<S> for Counter {
    const NAME: &'static str = "counter";
    const KEEP: Duration = Duration::from_secs(60);
    type Action = Press;

    fn draw(&self, ui: &mut Ui<Press>) -> CreateMessage {
        let mut buttons = vec![
            Button::primary(ui.on(Press::Add(1)), "+1"),
            Button::primary(ui.on(Press::Nothing), "?"),
            Button::primary(ui.on(Press::Done), "Done"),
        ];
        if self.count >= 2 {
            buttons.push(Button::primary(ui.on(Press::Add(-1)), "-1"));
        }
        let menu =
            StringSelect::new(ui.on(Press::Pick), [SelectOption::new("five", "5"), SelectOption::new("six", "6")]);
        CreateMessage::new()
            .content(format!("It is {}.", self.count))
            .component(ActionRow::new(buttons))
            .component(ActionRow::new([menu]))
    }

    fn may_use(&self, user: UserId) -> bool {
        self.owner.is_none_or(|owner| owner == user)
    }

    async fn act(&mut self, action: Press, ctx: &ComponentContext<S>) -> kido::Result<After> {
        match action {
            Press::Add(number) => self.count += number,
            Press::Pick => {
                self.count = ctx.values::<String>().first().and_then(|text| text.parse().ok()).unwrap_or_default()
            }
            Press::Nothing => {
                ctx.reply("It counts.").await?;
                return Ok(After::Stay);
            }
            Press::Done => return Ok(After::End),
        }
        Ok(After::Draw)
    }
}

/// Count
#[derive(Command)]
#[command(prefix)]
struct Count;

impl<S: State> Run<S> for Count {
    async fn run(self, ctx: Context<S>) -> kido::Result {
        ctx.show(Counter { count: 0, owner: Some(ctx.user().id) }).await?;
        Ok(())
    }
}

fn id(message: &Value, row: usize, index: usize) -> String {
    message["components"][row]["components"][index]["custom_id"].as_str().unwrap().to_owned()
}

fn screen_of(custom_id: &str) -> ScreenId {
    custom_id.split(':').nth(1).unwrap().parse().unwrap()
}

#[tokio::test]
async fn a_screen_changes_with_clicks_and_outlives_the_bot() {
    let folder = std::env::temp_dir().join(format!("kido-screens-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join("bot.data");
    let bot =
        || Client::builder(token()).command::<Count>().screen::<Counter>().storage(FileStorage::open(&file).unwrap());

    let mut first = start(bot()).await;
    let command = first.command("count", json!([])).await;
    let message = first.response(&command).await["data"].clone();
    assert_eq!(message["content"], "It is 0.");
    let plus = id(&message, 0, 0);
    let click = first.click(&plus).await;
    let update = first.response(&click).await;
    assert_eq!((&update["type"], &update["data"]["content"]), (&json!(7), &json!("It is 1.")));
    assert_eq!(id(&update["data"], 0, 0), plus, "the same action keeps its ID");
    let stranger = first.interaction(3, json!({ "custom_id": plus, "component_type": 2 }), member("9")).await;
    assert_eq!(first.answer(&stranger).await, "This is not for you.");
    let click = first.click(&id(&message, 0, 1)).await;
    assert_eq!(first.answer(&click).await, "It counts.");
    first.stop().await;

    let mut second = start(bot()).await;
    let pick = json!({ "custom_id": id(&message, 1, 0), "component_type": 3, "values": ["5"] });
    let click = second.interaction(3, pick, member(MIA)).await;
    let update = second.response(&click).await["data"].clone();
    assert_eq!(update["content"], "It is 5.");
    let minus = id(&update, 0, 3);

    // Now the message is known, so the bot can change it on its own.
    let screen = screen_of(&plus);
    let client = second.running.client().clone();
    assert!(client.change_screen::<Counter>(&screen, |counter| counter.count = 1).await.unwrap());
    let edit = second.discord.rest.take("PATCH", "/messages/70").await.json();
    assert_eq!(edit["content"], "It is 1.");

    // A button that is gone by now does nothing, and neither does one that somebody made up.
    for custom_id in [minus, format!("counter:{screen}:12")] {
        let click = second.click(&custom_id).await;
        assert_eq!(second.response(&click).await["data"]["content"], "It is 1.");
    }

    let click = second.click(&id(&message, 0, 2)).await;
    let last = second.response(&click).await["data"].clone();
    assert_eq!(
        (&last["content"], &last["components"][0]["components"][0]["disabled"]),
        (&json!("It is 1."), &json!(true))
    );
    let late = second.click(&plus).await;
    assert_eq!(second.answer(&late).await, "This menu has expired.");
    assert!(!client.change_screen::<Counter>(&screen, |_| {}).await.unwrap());
    second.stop().await;
    std::fs::remove_dir_all(&folder).unwrap();
}

#[tokio::test]
async fn a_dashboard_stays_up_to_date_and_ends() {
    let clock = Clock::manual(Timestamp::now());
    let storage = Arc::new(InMemoryStorage::default());
    let bot = start(Client::builder(token()).screen::<Counter>().clock(clock.clone()).storage(storage.clone())).await;
    let client = bot.running.client().clone();
    bot.discord.rest.once(
        "POST",
        "/channels/60/messages",
        kido_test::Reply::json(json!({ "id": "900", "channel_id": "60" })),
    );
    let screen = client.send_screen(ChannelId::new(60), Counter { count: 3, owner: None }).await.unwrap();
    assert!(client.change_screen::<Counter>(&screen, |counter| counter.count += 1).await.unwrap());
    assert_eq!(bot.discord.rest.take("PATCH", "/channels/60/messages/900").await.json()["content"], "It is 4.");

    clock.advance(Duration::from_secs(61));
    assert!(!client.change_screen::<Counter>(&screen, |_| {}).await.unwrap(), "its time is over");
    clock.advance(Duration::from_secs(600));
    let gone = async {
        while !storage.list("screen:counter").await.unwrap().is_empty() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(20), gone).await.expect("nobody removed the old screen");
    bot.stop().await;
}

#[tokio::test]
async fn an_unknown_screen_is_an_error() {
    let bot = start(Client::builder(token())).await;
    let client = bot.running.client().clone();
    let error = client.send_screen(ChannelId::new(60), Counter { count: 0, owner: None }).await.unwrap_err();
    assert!(error.to_string().contains("ClientBuilder::screen"), "{error}");
    bot.stop().await;
}
