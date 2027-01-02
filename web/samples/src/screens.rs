//! Samples for the guide on screens.

use std::time::Duration;

use kido::client::ClientBuilder;
use kido::context::ComponentContext;
use kido::prelude::*;
use kido::screen::{After, Screen, ScreenId, Ui};
use serde::{Deserialize, Serialize};

// #region screen
#[derive(Serialize, Deserialize)]
struct Party {
    host: UserId,
    guests: Vec<UserId>,
}

#[derive(Serialize)]
enum Press {
    Join,
    Leave,
    Close,
}

impl<S: State> Screen<S> for Party {
    const NAME: &'static str = "party";
    type Action = Press;

    fn draw(&self, ui: &mut Ui<Press>) -> CreateMessage {
        let guests = self.guests.iter().map(|guest| guest.mention());
        let buttons = [
            Button::primary(ui.on(Press::Join), "Join"),
            Button::primary(ui.on(Press::Leave), "Leave"),
            Button::primary(ui.on(Press::Close), "Close"),
        ];
        CreateMessage::new()
            .content(format!(
                "Guests: {}",
                guests.collect::<Vec<_>>().join(", ")
            ))
            .component(ActionRow::new(buttons))
    }

    async fn act(
        &mut self,
        press: Press,
        ctx: &ComponentContext<S>,
    ) -> kido::Result<After> {
        let user = ctx.user().id;
        self.guests.retain(|guest| *guest != user);
        match press {
            Press::Join => self.guests.push(user),
            Press::Leave => {}
            Press::Close if user == self.host => return Ok(After::End),
            Press::Close => {
                ctx.reply("Only the host can do that.").await?;
                return Ok(After::Stay);
            }
        }
        Ok(After::Draw)
    }
}
// #endregion

// #region show
/// Start a party
#[derive(Command)]
struct StartParty;

impl<S: State> Run<S> for StartParty {
    async fn run(self, ctx: Context<S>) -> kido::Result {
        let host = ctx.user().id;
        ctx.show(Party { host, guests: vec![host] }).await?;
        Ok(())
    }
}

fn bot(token: &str) -> ClientBuilder<()> {
    Client::builder(token).command::<StartParty>().screen::<Party>()
}
// #endregion

#[derive(Serialize, Deserialize)]
struct Status {
    online: usize,
}

impl<S: State> Screen<S> for Status {
    const NAME: &'static str = "status";
    type Action = ();

    fn draw(&self, _: &mut Ui<()>) -> CreateMessage {
        CreateMessage::new().content(format!("{} online", self.online))
    }

    async fn act(
        &mut self,
        (): (),
        _: &ComponentContext<S>,
    ) -> kido::Result<After> {
        Ok(After::Stay)
    }
}

async fn count_players() -> usize {
    0
}

// #region dashboard
async fn dashboard(client: Client<()>, channel: ChannelId) -> kido::Result {
    let id: ScreenId =
        client.send_screen(channel, Status { online: 0 }).await?;
    loop {
        tokio::time::sleep(Duration::from_secs(60)).await;
        let online = count_players().await;
        let change = |status: &mut Status| status.online = online;
        if !client.change_screen(&id, change).await? {
            return Ok(());
        }
    }
}
// #endregion
