//! Forms that open again, and several forms in a row.

#![allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "a failure here is a failed test")]

mod support;

use std::time::Duration;

use kido::dialog::Steps;
use kido::modal::Color;
use kido::prelude::*;
use serde_json::{Value, json};
use support::*;

#[derive(Choice)]
enum Size {
    Small,
    Large,
}

/// An order with inputs of most kinds.
#[derive(Modal)]
#[modal("order:{number}", title = "Order")]
struct Order {
    number: u32,
    /// Name
    name: String,
    /// Size
    #[input(expanded)]
    size: Size,
    /// Extras
    extras: Vec<Size>,
    /// For
    people: Vec<User>,
    /// Color
    color: Color,
}

/// Order something
#[derive(Command)]
struct Open;

impl<S: State> Run<S> for Open {
    async fn run(self, ctx: Context<S>) -> kido::Result {
        ctx.open(Order::form(5)).await
    }
}

impl<S: State> Run<S> for Order {
    async fn run(self, ctx: ModalContext<S>) -> kido::Result {
        if self.name.len() < 3 {
            return ctx.try_again(Order::form(self.number), "The name is too short.").await;
        }
        let extras = self.extras.iter().filter(|extra| matches!(extra, Size::Large)).count();
        let text = format!("{} {} {} {}", self.number, self.name, matches!(self.size, Size::Small), extras);
        ctx.reply(format!("{text} {} {}", self.people.len(), self.color.0)).await?;
        Ok(())
    }
}

fn sent(custom_id: &Value, name: &str) -> Value {
    let input = |kind: u32, id: &str, rest: Value| {
        let mut input = json!({ "type": kind, "custom_id": id });
        input.as_object_mut().unwrap().extend(rest.as_object().unwrap().clone());
        json!({ "type": 18, "component": input })
    };
    json!({
        "custom_id": custom_id,
        "components": [
            input(4, "name", json!({ "value": name })),
            input(21, "size", json!({ "value": "Small" })),
            input(3, "extras", json!({ "values": ["Large"] })),
            input(5, "people", json!({ "values": ["9"] })),
            input(28, "color", json!({ "value": 255 })),
        ],
        "resolved": { "users": { "9": user("9") } },
    })
}

#[tokio::test]
async fn a_wrong_form_opens_again_filled_in() {
    let mut bot = start(Client::builder(token()).command::<Open>().modal::<Order>()).await;
    let command = bot.command("open", json!([])).await;
    let form = bot.response(&command).await["data"].clone();

    let submit = bot.interaction(5, sent(&form["custom_id"], "Al"), member(MIA)).await;
    let message = bot.response(&submit).await["data"].clone();
    assert_eq!((&message["content"], &message["flags"]), (&json!("The name is too short."), &json!(64)));
    let button = message["components"][0]["components"][0].clone();
    assert_eq!(button["label"], "Order");
    let button = button["custom_id"].as_str().unwrap();

    let stranger = bot.interaction(3, json!({ "custom_id": button, "component_type": 2 }), member("9")).await;
    assert_eq!(bot.answer(&stranger).await, "This is not for you.");
    let click = bot.click(button).await;
    let again = bot.response(&click).await;
    assert_eq!((&again["type"], &again["data"]["custom_id"]), (&json!(9), &form["custom_id"]));
    let input = |index: usize| again["data"]["components"][index]["component"].clone();
    assert_eq!(input(0)["value"], "Al");
    let picked = |index: usize| {
        let options = input(index)["options"].as_array().unwrap().clone();
        options.iter().map(|option| option["default"] == true).collect::<Vec<_>>()
    };
    assert_eq!((picked(1), picked(2)), (vec![true, false], vec![false, true]));
    assert_eq!(input(3)["default_values"], json!([{ "id": "9", "type": "user" }]));
    assert_eq!(input(4)["default"], 255);

    let submit = bot.interaction(5, sent(&form["custom_id"], "Alma"), member(MIA)).await;
    assert_eq!(bot.answer(&submit).await, "5 Alma true 1 1 255");
    let made_up = bot.click("kido.again.AAAAAAAAAAAAAAAAAAAA").await;
    assert_eq!(bot.answer(&made_up).await, "This menu has expired.");
    bot.stop().await;
}

/// Who it is.
#[derive(Modal)]
#[modal("person", title = "You")]
struct Person {
    /// Name
    name: String,
}

/// Where it is.
#[derive(Modal)]
#[modal("address", title = "Address")]
struct Address {
    /// City
    city: String,
}

/// Sign up
#[derive(Command)]
#[command(prefix)]
struct SignUp;

impl<S: State> Run<S> for SignUp {
    async fn run(self, ctx: Context<S>) -> kido::Result {
        let mut steps = Steps::new(&ctx).button("Go on").time(Duration::from_secs(2));
        let person = loop {
            let Some(person) = steps.ask::<Person>(Person::form()).await? else { return Ok(()) };
            if person.name.len() >= 3 {
                break person;
            }
            steps.say("This is too short.");
        };
        steps.say("And where?");
        let Some(address) = steps.ask::<Address>(Address::form()).await? else { return Ok(()) };
        steps.finish(format!("{} from {}", person.name, address.city)).await
    }
}

fn text_form(form: &Value, name: &str, value: &str) -> Value {
    let input = json!({ "type": 18, "component": { "type": 4, "custom_id": name, "value": value } });
    json!({ "custom_id": form["custom_id"], "components": [input] })
}

fn button(message: &Value) -> String {
    assert_eq!(message["components"][0]["components"][0]["label"], "Go on");
    message["components"][0]["components"][0]["custom_id"].as_str().unwrap().to_owned()
}

#[tokio::test]
async fn forms_follow_each_other() {
    let mut bot = start(Client::builder(token()).command::<SignUp>()).await;
    let command = bot.command("sign-up", json!([])).await;
    let first = bot.response(&command).await;
    assert_eq!((&first["type"], &first["data"]["title"]), (&json!(9), &json!("You")));

    // Too short, so the same form comes again.
    let submit = bot.interaction(5, text_form(&first["data"], "name", "Al"), member(MIA)).await;
    let message = bot.response(&submit).await;
    assert_eq!((&message["type"], &message["data"]["content"]), (&json!(4), &json!("This is too short.")));
    let click = bot.click(&button(&message["data"])).await;
    let again = bot.response(&click).await["data"].clone();
    assert_eq!(again["components"][0]["component"]["value"], "Al");
    // The user closes it and opens it once more.
    let click = bot.click(&button(&message["data"])).await;
    let again = bot.response(&click).await["data"].clone();

    // From now on the message changes, and there are no more of them.
    let submit = bot.interaction(5, text_form(&again, "name", "Alma"), member(MIA)).await;
    let message = bot.response(&submit).await;
    assert_eq!((&message["type"], &message["data"]["content"]), (&json!(7), &json!("And where?")));
    let click = bot.click(&button(&message["data"])).await;
    let second = bot.response(&click).await["data"].clone();
    assert_eq!(second["title"], "Address");
    let submit = bot.interaction(5, text_form(&second, "city", "Oslo"), member(MIA)).await;
    let last = bot.response(&submit).await;
    assert_eq!((&last["type"], &last["data"]["content"]), (&json!(7), &json!("Alma from Oslo")));
    assert_eq!(last["data"]["components"], json!([]));
    bot.stop().await;
}

#[tokio::test]
async fn steps_end_if_nobody_goes_on() {
    let mut bot = start(Client::builder(token()).command::<SignUp>()).await;
    let command = bot.command("sign-up", json!([])).await;
    let first = bot.response(&command).await["data"].clone();
    let submit = bot.interaction(5, text_form(&first, "name", "Alma"), member(MIA)).await;
    let message = bot.response(&submit).await["data"].clone();
    let edit = bot.discord.rest.take("PATCH", "").await.json();
    assert_eq!(edit["components"][0]["components"][0]["disabled"], true);
    let late = bot.click(&button(&message)).await;
    assert_eq!(bot.answer(&late).await, "This menu has expired.");
    bot.stop().await;
}
