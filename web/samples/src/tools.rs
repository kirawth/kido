//! Ready-made tools.

mod automod {
    // #region automod
    use std::sync::Arc;
    use std::time::Duration;

    use kido::automod::{AutoMod, Filter, Violation};
    use kido::prelude::*;

    async fn punish<S: State>(
        client: Client<S>,
        violation: Arc<Violation>,
    ) -> kido::Result {
        for (channel, message) in &violation.messages {
            client.http().delete_message(*channel, *message).await?;
        }
        let author = violation.message.author.mention();
        let text = format!("{author}, please do not do that.");
        violation.message.channel_id.send(&client, text).await?;
        Ok(())
    }

    fn bot(token: &str) -> kido::client::ClientBuilder<()> {
        let rules = AutoMod::new()
            .filter(Filter::words(["badword", "worse*"]))
            .filter(Filter::invites())
            .filter(Filter::links().allow(["wikipedia.org"]))
            .filter(Filter::mentions(6))
            .filter(Filter::spam(5, Duration::from_secs(5)))
            .filter(Filter::repeats(3, Duration::from_secs(60)));
        Client::builder(token).plugin(rules).app_event(punish)
    }
    // #endregion
}

mod raid {
    use std::sync::Arc;
    use std::time::Duration;

    use kido::client::ClientBuilder;
    use kido::prelude::*;
    // #region raid
    use kido::automod::{AutoMod, Raid};

    async fn alarm<S: State>(
        client: Client<S>,
        raid: Arc<Raid>,
    ) -> kido::Result {
        const TEAM: ChannelId = ChannelId::new(123456789012345678);
        let text = format!("{} people joined at once!", raid.members.len());
        TEAM.send(&client, text).await?;
        Ok(())
    }

    fn add(bot: ClientBuilder<()>) -> ClientBuilder<()> {
        let rules = AutoMod::new().raid(20, Duration::from_secs(10));
        bot.plugin(rules).app_event(alarm)
    }
    // #endregion
}

mod rest {
    use std::time::Duration;

    use kido::cooldown::Limit;
    use kido::model::body::{CreateMessage, ExecuteWebhook};
    use kido::prelude::*;

    async fn webhook<S: State>(
        client: &Client<S>,
        channel: ChannelId,
    ) -> kido::Result {
        // #region webhook
        let message =
            ExecuteWebhook::new("Who goes there?").username("The Guard");
        client.webhooks().send(channel, message).await?;
        // #endregion
        Ok(())
    }

    async fn transcript<S: State>(
        client: &Client<S>,
        ticket: ChannelId,
        log: ChannelId,
    ) -> kido::Result {
        // #region transcript
        let transcript = client.transcript(ticket, 5_000).await?;
        let file = transcript.into_file("ticket.html");
        log.send(client, CreateMessage::new().file(file)).await?;
        // #endregion
        Ok(())
    }

    fn preview(message: &CreateMessage) -> kido::Result {
        // #region preview
        std::fs::write("preview.html", message.preview())?;
        // #endregion
        Ok(())
    }

    async fn weather<S: State>(client: &Client<S>) -> kido::Result {
        // #region limit
        let hour = Duration::from_secs(60 * 60);
        let limit = Limit::new(100, hour);
        if let Some(wait) = client.take_use("weather", limit).await? {
            let seconds = wait.as_secs();
            return Err(format!("ask again in {seconds} seconds").into());
        }
        // Ask the weather service.
        // #endregion
        Ok(())
    }
}
