//! Errors.

// #region error
use std::fmt;

use kido::client::ErrorContext;
use kido::prelude::*;

/// An error whose text is meant for the user.
#[derive(Debug)]
struct Told(&'static str);

impl fmt::Display for Told {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for Told {}

async fn on_error<S: State>(
    error_ctx: ErrorContext<S>,
    error: kido::Error,
) {
    let text = match error.downcast_ref::<Told>() {
        Some(Told(text)) => *text,
        None => {
            eprintln!("{} failed: {error}", error_ctx.name);
            "Something went wrong. We are looking into it."
        }
    };
    if let Some(ctx) = error_ctx.context {
        // The interaction may be gone, and then nobody can be told.
        ctx.reply(CreateMessage::new().content(text).ephemeral())
            .await
            .ok();
    }
}
// #endregion

fn bot(token: &str) -> kido::client::ClientBuilder<()> {
    // #region register
    Client::builder(token).on_error(on_error)
    // #endregion
}

mod http {
    use kido::http::Http;
    use kido::prelude::*;

    // #region http
    /// Sends a direct message. Returns `false` if the user does not accept any.
    async fn try_message(
        http: &Http,
        channel: ChannelId,
        text: &str,
    ) -> kido::Result<bool> {
        const CANNOT_MESSAGE_THIS_USER: u32 = 50007;
        match http.create_message(channel, text).await {
            Ok(_) => Ok(true),
            Err(error)
                if error.discord().is_some_and(|error| {
                    error.code == CANNOT_MESSAGE_THIS_USER
                }) =>
            {
                Ok(false)
            }
            Err(error) => Err(error.into()),
        }
    }
    // #endregion
}
