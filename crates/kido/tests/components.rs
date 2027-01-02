//! Components, modals and collectors.

mod support;

use std::time::Duration;

use std::sync::Arc;

use kido::component::Component;
use kido::prelude::*;
use serde_json::{Value, json};
use support::*;

#[derive(Component)]
#[component("ticket:{id}:close")]
struct CloseTicket {
    id: u64,
}

impl<S: State> Run<S> for CloseTicket {
    async fn run(self, ctx: ComponentContext<S>) -> kido::Result {
        ctx.update(format!("ticket {} closed", self.id)).await
    }
}

#[derive(Component, Debug, PartialEq)]
#[component("color:{note}", defer)]
struct PickColor {
    note: String,
}

#[derive(Choice, Debug)]
enum Color {
    Red,
    Blue,
}

impl<S: State> Run<S> for PickColor {
    async fn run(self, ctx: ComponentContext<S>) -> kido::Result {
        ctx.update(format!("{} {:?}", self.note, ctx.values::<Color>())).await
    }
}

fn press(custom_id: &str, values: Value) -> Value {
    json!({ "custom_id": custom_id, "component_type": 3, "values": values })
}

#[tokio::test]
async fn a_button_carries_its_values_back() {
    let mut bot = start(Client::builder(token()).component::<CloseTicket>().component::<PickColor>()).await;
    let button = serde_json::to_value(CloseTicket { id: 12 }.button("Close")).unwrap();
    assert_eq!(button["custom_id"], "ticket:12:close");
    let id = bot.click("ticket:12:close").await;
    let response = bot.response(&id).await;
    assert_eq!((&response["type"], &response["data"]["content"]), (&json!(7), &json!("ticket 12 closed")));

    // Deferred, so the update edits the message.
    let menu = PickColor { note: "a:b%".into() }.choice_select::<Color>();
    let menu = serde_json::to_value(menu).unwrap();
    assert_eq!(menu["options"][1], json!({ "label": "Blue", "value": "Blue" }));
    let data = press(menu["custom_id"].as_str().unwrap(), json!(["Blue", "Green"]));
    let id = bot.interaction(3, data, member(MIA)).await;
    assert_eq!(bot.response(&id).await, json!({ "type": 6 }));
    let edit = bot.discord.rest.take("PATCH", "/messages/@original").await.json();
    assert_eq!(edit["content"], "a:b% [Blue]");
    bot.stop().await;
}

#[tokio::test]
async fn what_nothing_handles_has_expired() {
    let mut bot = start(Client::builder(token()).component::<CloseTicket>()).await;
    for custom_id in ["ticket:abc:close", "ticket:12:open", "old", ""] {
        let id = bot.click(custom_id).await;
        assert_eq!(bot.answer(&id).await, "This menu has expired.", "{custom_id}");
    }
    let form = json!({ "custom_id": "old", "components": [] });
    let id = bot.interaction(5, form, member(MIA)).await;
    assert_eq!(bot.answer(&id).await, "This menu has expired.");
    bot.stop().await;

    // Nothing is said where something else may answer.
    let itself = Client::builder(token()).event(|_, _: Arc<InteractionCreate>| async { Ok(()) });
    for builder in [Client::builder(token()).component::<CloseTicket>().answer_expired(false), itself] {
        let mut bot = start(builder).await;
        bot.click("old").await;
        bot.quiet("POST", "/callback").await;
        bot.stop().await;
    }
}

/// What a user did.
#[derive(Modal)]
#[modal("report:{user}", title = "Report a user")]
struct Report {
    user: UserId,
    /// What happened?
    #[input(paragraph, placeholder = "Everything", min = 5, max = 1000)]
    details: String,
    /// How bad?
    #[input(expanded, description = "Be fair")]
    color: Color,
    /// Witnesses
    witnesses: Option<Vec<User>>,
    /// Warn them
    warn: bool,
}

/// Report a user
#[derive(Command)]
struct Open {
    /// Who
    user: UserId,
}

impl<S: State> Run<S> for Open {
    async fn run(self, ctx: Context<S>) -> kido::Result {
        ctx.open(Report::form(self.user).prefill("details", "They ")).await
    }
}

impl<S: State> Run<S> for Report {
    async fn run(self, ctx: ModalContext<S>) -> kido::Result {
        let witnesses: Vec<_> = self.witnesses.unwrap_or_default().into_iter().map(|user| user.username).collect();
        let text = format!("{} {} {:?} {witnesses:?} {}", self.user, self.details, self.color, self.warn);
        ctx.reply(text).await?;
        Ok(())
    }
}

#[tokio::test]
async fn a_form_comes_back_as_a_struct() {
    let mut bot = start(Client::builder(token()).command::<Open>().modal::<Report>()).await;
    let id = bot.command("open", json!([{ "name": "user", "type": 6, "value": "9" }])).await;
    let form = bot.response(&id).await;
    let choice = |name: &str| json!({ "label": name, "value": name });
    assert_eq!(
        form,
        json!({ "type": 9, "data": { "custom_id": "report:9", "title": "Report a user", "components": [
            { "type": 18, "label": "What happened?", "component": {
                "type": 4, "custom_id": "details", "style": 2, "min_length": 5, "max_length": 1000, "required": true,
                "placeholder": "Everything", "value": "They " } },
            { "type": 18, "label": "How bad?", "description": "Be fair", "component": {
                "type": 21, "custom_id": "color", "options": [choice("Red"), choice("Blue")], "required": true } },
            { "type": 18, "label": "Witnesses", "component": {
                "type": 5, "custom_id": "witnesses", "max_values": 10, "required": false } },
            { "type": 18, "label": "Warn them", "component": { "type": 23, "custom_id": "warn" } },
        ] } })
    );

    let submitted = |witnesses: Value| {
        json!({
            "custom_id": "report:9",
            "components": [
                { "type": 18, "id": 1, "component": { "type": 4, "id": 2, "custom_id": "details", "value": "They lied" } },
                { "type": 18, "id": 3, "component": { "type": 21, "id": 4, "custom_id": "color", "value": "Red" } },
                { "type": 18, "id": 5, "component": { "type": 5, "id": 6, "custom_id": "witnesses", "values": witnesses } },
                { "type": 18, "id": 7, "component": { "type": 23, "id": 8, "custom_id": "warn", "value": true } },
            ],
            "resolved": { "users": { "5": user("5") } },
        })
    };
    for (witnesses, expected) in [(json!(["5"]), "[\"user5\"]"), (json!([]), "[]")] {
        let id = bot.interaction(5, submitted(witnesses), member(MIA)).await;
        assert_eq!(bot.answer(&id).await, format!("9 They lied Red {expected} true"));
    }
    bot.stop().await;
}

/// Ask first
#[derive(Command)]
struct Ask;

impl<S: State> Run<S> for Ask {
    async fn run(self, ctx: Context<S>) -> kido::Result {
        let me = ctx.user().id;
        let mut clicks =
            ctx.client().collect_components::<CloseTicket>(Duration::from_millis(400), move |ticket, click| {
                ticket.id == 1 && click.user().id == me
            });
        ctx.reply("Sure?").await?;
        let mut count = 0;
        while let Some((ticket, click)) = clicks.next().await {
            count += 1;
            click.update(format!("ticket {} click {count}", ticket.id)).await?;
        }
        ctx.reply(format!("{count} clicks")).await?;
        Ok(())
    }
}

#[tokio::test]
async fn collectors_take_what_they_want_until_time_is_up() {
    let mut bot = start(Client::builder(token()).command::<Ask>().component::<CloseTicket>()).await;
    let id = bot.command("ask", json!([])).await;
    assert_eq!(bot.answer(&id).await, "Sure?");
    let mine = bot.click("ticket:1:close").await;
    assert_eq!(bot.response(&mine).await["data"]["content"], "ticket 1 click 1");
    // The wrong ticket and the wrong user go to the registered handler.
    let other = bot.click("ticket:2:close").await;
    assert_eq!(bot.response(&other).await["data"]["content"], "ticket 2 closed");
    let stranger = bot.interaction(3, press("ticket:1:close", json!([])), member("9")).await;
    assert_eq!(bot.response(&stranger).await["data"]["content"], "ticket 1 closed");

    let summary = bot.discord.rest.take("POST", &format!("/token{id}")).await.json();
    assert_eq!(summary["content"], "1 clicks");
    let late = bot.click("ticket:1:close").await;
    assert_eq!(bot.response(&late).await["data"]["content"], "ticket 1 closed");
    bot.stop().await;
}

#[derive(Component)]
#[component("ticket:{action}:close")]
struct Clash {
    #[allow(dead_code, reason = "only registered")]
    action: String,
}

impl<S: State> Run<S> for Clash {
    async fn run(self, _: ComponentContext<S>) -> kido::Result {
        Ok(())
    }
}

#[tokio::test]
async fn ambiguous_patterns_stop_the_start_and_name_both_types() {
    let result = Client::builder(token()).component::<CloseTicket>().component::<Clash>().start().await;
    let error = result.err().unwrap().to_string();
    assert!(error.contains("CloseTicket") && error.contains("Clash") && error.contains("same custom ID"), "{error}");
}

#[tokio::test]
async fn long_custom_ids_are_an_error_before_sending() {
    #[derive(Command)]
    /// Send a button
    struct Send;

    impl<S: State> Run<S> for Send {
        async fn run(self, ctx: Context<S>) -> kido::Result {
            let button = PickColor { note: "x".repeat(100) }.button("Go");
            ctx.reply(CreateMessage::new().component(ActionRow::new([button]))).await?;
            Ok(())
        }
    }

    let (sender, mut errors) = tokio::sync::mpsc::unbounded_channel();
    let bot = Client::builder(token()).command::<Send>().on_error(move |_, error| {
        sender.send(error.to_string()).unwrap();
        async {}
    });
    let mut bot = start(bot).await;
    bot.command("send", json!([])).await;
    let error = errors.recv().await.unwrap();
    assert!(error.contains("custom_id") && error.contains("100"), "{error}");
    bot.quiet("POST", "/callback").await;
    bot.stop().await;
}

#[derive(Component, Debug, PartialEq)]
#[component("names:{captures}:{inputs}")]
struct OddNames {
    captures: u8,
    inputs: u8,
}

#[derive(Modal, Debug, PartialEq)]
#[modal("odd:{captures}:{inputs}", title = "Odd names")]
struct OddForm {
    captures: u8,
    inputs: u8,
    /// Style
    style: String,
}

impl<S: State> Run<S> for OddNames {
    async fn run(self, ctx: ComponentContext<S>) -> kido::Result {
        ctx.update(format!("{self:?}")).await
    }
}

impl<S: State> Run<S> for OddForm {
    async fn run(self, ctx: ModalContext<S>) -> kido::Result {
        ctx.update(format!("{self:?}")).await
    }
}

#[tokio::test]
async fn fields_can_have_the_names_the_derives_use() {
    let bot = Client::builder(token()).component::<OddNames>().modal::<OddForm>();
    let mut bot = start(bot).await;
    let id = bot.click(&OddNames { captures: 1, inputs: 2 }.custom_id()).await;
    assert_eq!(bot.response(&id).await["data"]["content"], "OddNames { captures: 1, inputs: 2 }");
    let form = OddForm::form(3, 4);
    let input = json!({ "type": 18, "component": { "type": 4, "custom_id": "style", "value": "x" } });
    let data = json!({ "custom_id": form.custom_id, "components": [input] });
    let id = bot.interaction(5, data, member(MIA)).await;
    assert_eq!(bot.response(&id).await["data"]["content"], "OddForm { captures: 3, inputs: 4, style: \"x\" }");
    bot.stop().await;
}
