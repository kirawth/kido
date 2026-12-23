//! Forms.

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
