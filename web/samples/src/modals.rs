//! Forms.

use kido::dialog::Steps;
use kido::prelude::*;

// #region modal
#[derive(Modal)]
#[modal("feedback:{topic}", title = "Feedback")]
struct Feedback {
    topic: String,
    /// How was it?
    #[input(expanded)]
    rating: Rating,
    /// Tell us more
    #[input(paragraph, max = 1000)]
    details: Option<String>,
    /// Screenshots
    images: Option<Vec<Attachment>>,
}

#[derive(Choice)]
enum Rating {
    Good,
    Bad,
}

impl<S: State> Run<S> for Feedback {
    async fn run(self, ctx: ModalContext<S>) -> kido::Result {
        let answer = match self.rating {
            Rating::Good => "Glad to hear that!",
            Rating::Bad => "Thank you, we will do better.",
        };
        ctx.reply(CreateMessage::new().content(answer).ephemeral()).await?;
        Ok(())
    }
}
// #endregion

// #region open
/// Tell us what you think
#[derive(Command)]
struct GiveFeedback;

impl<S: State> Run<S> for GiveFeedback {
    async fn run(self, ctx: Context<S>) -> kido::Result {
        ctx.open(
            Feedback::form("bot".to_owned()).prefill("details", "I like "),
        )
        .await
    }
}
// #endregion

fn bot(token: &str) -> kido::client::ClientBuilder<()> {
    // #region register
    Client::builder(token).command::<GiveFeedback>().modal::<Feedback>()
    // #endregion
}

/// Who it is.
#[derive(Modal)]
#[modal("person", title = "You")]
struct Person {
    /// Name
    name: String,
    /// Age
    age: String,
}

// #region again
impl<S: State> Run<S> for Person {
    async fn run(self, ctx: ModalContext<S>) -> kido::Result {
        let Ok(age) = self.age.parse::<u8>() else {
            return ctx
                .try_again(Person::form(), "The age has to be a number.")
                .await;
        };
        ctx.reply(format!("{} is {age}.", self.name)).await?;
        Ok(())
    }
}
// #endregion

/// Where it goes.
#[derive(Modal)]
#[modal("address", title = "Address")]
struct Address {
    /// City
    city: String,
}

// #region steps
/// Order a pizza
#[derive(Command)]
struct Order;

impl<S: State> Run<S> for Order {
    async fn run(self, ctx: Context<S>) -> kido::Result {
        let mut steps = Steps::new(&ctx);
        let Some(person) = steps.ask::<Person>(Person::form()).await?
        else {
            return Ok(());
        };
        steps.say("Thank you. Where do you live?");
        let Some(address) = steps.ask::<Address>(Address::form()).await?
        else {
            return Ok(());
        };
        let text = format!("{}, we go to {}.", person.name, address.city);
        steps.finish(text).await
    }
}
// #endregion
