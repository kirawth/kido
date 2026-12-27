//! The ticket bot that visitors of the landing page can click through.

use kido::model::body::{CreateThread, UpdateChannel};
use kido::prelude::*;

// #region panel
/// Post the button that opens tickets
#[derive(Command)]
struct Panel;

impl<S: State> Run<S> for Panel {
    async fn run(self, ctx: Context<S>) -> kido::Result {
        let button = OpenTicket.button("Open a ticket");
        let panel = Container::new()
            .accent_color(0xFFD23F)
            .child("## Need help?\nWe will talk in private.")
            .child(ActionRow::new([button]));
        ctx.reply(panel).await?;
        Ok(())
    }
}
// #endregion

// #region form
#[derive(Component)]
#[component("ticket:open")]
struct OpenTicket;

impl<S: State> Run<S> for OpenTicket {
    async fn run(self, ctx: ComponentContext<S>) -> kido::Result {
        ctx.open(TicketForm::form()).await
    }
}

#[derive(Modal)]
#[modal("ticket:new", title = "Open a ticket")]
struct TicketForm {
    /// What is it about?
    #[input(max = 80)]
    subject: String,
}
// #endregion

// #region thread
impl<S: State> Run<S> for TicketForm {
    async fn run(self, ctx: ModalContext<S>) -> kido::Result {
        let owner = ctx.user().id;
        let thread = CreateThread::new(&*self.subject)
            .kind(ChannelType::PrivateThread);
        let thread =
            ctx.http().create_thread(ctx.channel_id(), thread).await?;
        let close = CloseTicket { owner }.button("Close");
        let ticket = Container::new()
            .child(format!("## {}\n{}", self.subject, owner.mention()))
            .child(ActionRow::new([close.style(ButtonStyle::Danger)]));
        ctx.http().create_message(thread.id, ticket).await?;
        ctx.reply(format!("It is here: {}", thread.id.mention())).await?;
        Ok(())
    }
}
// #endregion

// #region close
#[derive(Component)]
#[component("ticket:close:{owner}")]
struct CloseTicket {
    owner: UserId,
}

impl<S: State> Run<S> for CloseTicket {
    async fn run(self, ctx: ComponentContext<S>) -> kido::Result {
        // Everyone in the thread sees the button.
        if ctx.user().id != self.owner {
            ctx.reply("This is not your ticket.").await?;
            return Ok(());
        }
        ctx.reply("Ticket closed.").await?;
        let closed = UpdateChannel::new().archived(true).locked(true);
        ctx.http().update_channel(ctx.channel_id(), closed).await?;
        Ok(())
    }
}
// #endregion

pub fn bot(token: &str) -> kido::client::ClientBuilder<()> {
    Client::builder(token)
        .command::<Panel>()
        .component::<OpenTicket>()
        .modal::<TicketForm>()
        .component::<CloseTicket>()
}
