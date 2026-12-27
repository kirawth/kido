//! Support tickets: a button opens a form, the form opens a private thread, and a button closes it.
//!
//! Shows a message made of components, custom IDs with values in them, a form, and the check that such
//! values need.

use kido::client::ClientBuilder;
use kido::model::body::{CreateThread, UpdateChannel};
use kido::prelude::*;

/// Post the message with the button that opens tickets
#[derive(Command)]
#[command(name = "ticket-panel", permissions = Permissions::MANAGE_GUILD, contexts(Guild))]
struct Panel;

impl<S: State> Run<S> for Panel {
    async fn run(self, ctx: Context<S>) -> kido::Result {
        let panel = Container::new()
            .accent_color(0xFFD23F)
            .child("## Need help?\nOpen a ticket and we will talk in private.")
            .child(Separator::new())
            .child(ActionRow::new([OpenTicket.button("Open a ticket").style(ButtonStyle::Primary)]));
        ctx.http().create_message(ctx.channel_id(), panel).await?;
        ctx.reply(CreateMessage::new().content("The panel is up.").ephemeral()).await?;
        Ok(())
    }
}

#[derive(Component)]
#[component("ticket:open")]
struct OpenTicket;

impl<S: State> Run<S> for OpenTicket {
    async fn run(self, ctx: ComponentContext<S>) -> kido::Result {
        ctx.open(TicketForm::form()).await
    }
}

#[derive(Choice)]
enum Topic {
    Account,
    Payment,
    #[choice(name = "Something else")]
    Other,
}

#[derive(Modal)]
#[modal("ticket:new", title = "Open a ticket", defer = "ephemeral")]
struct TicketForm {
    /// What is it about?
    topic: Topic,
    /// Subject
    #[input(max = 80)]
    subject: String,
    /// What happened?
    #[input(paragraph, max = 1500, placeholder = "What did you do, and what did you expect?")]
    details: String,
}

impl<S: State> Run<S> for TicketForm {
    async fn run(self, ctx: ModalContext<S>) -> kido::Result {
        let owner = ctx.user().id;
        let thread = CreateThread::new(self.subject.clone()).kind(ChannelType::PrivateThread).invitable(false);
        let thread = ctx.http().create_thread(ctx.channel_id(), thread).await?;
        // The mention adds the user to the thread.
        let message = Container::new()
            .child(format!("## {}\n{} · {}", self.subject, self.topic.value(), owner.mention()))
            .child(self.details)
            .child(ActionRow::new([CloseTicket { owner }.button("Close").style(ButtonStyle::Danger)]));
        ctx.http().create_message(thread.id, message).await?;
        ctx.reply(format!("Your ticket is here: {}", thread.id.mention())).await?;
        Ok(())
    }
}

#[derive(Component)]
#[component("ticket:close:{owner}")]
struct CloseTicket {
    owner: UserId,
}

impl<S: State> Run<S> for CloseTicket {
    async fn run(self, ctx: ComponentContext<S>) -> kido::Result {
        // Everyone in the thread sees the button, so it has to be checked who pressed it.
        let is_staff = ctx.permissions().await?.contains(Permissions::MANAGE_THREADS);
        if ctx.user().id != self.owner && !is_staff {
            ctx.reply(CreateMessage::new().content("This is not your ticket.").ephemeral()).await?;
            return Ok(());
        }
        ctx.reply(format!("Closed by {}.", ctx.user().mention())).await?;
        ctx.http().update_channel(ctx.channel_id(), UpdateChannel::new().archived(true).locked(true)).await?;
        Ok(())
    }
}

pub fn bot(token: &str) -> ClientBuilder<()> {
    Client::builder(token).command::<Panel>().component::<OpenTicket>().modal::<TicketForm>().component::<CloseTicket>()
}

#[tokio::main]
async fn main() -> kido::Result {
    bot(&kido_examples::setup()?).run().await
}
