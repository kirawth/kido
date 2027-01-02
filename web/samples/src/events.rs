//! Gateway events.

// #region event
use std::sync::Arc;

use kido::prelude::*;

async fn welcome<S: State>(
    client: Client<S>,
    member: Arc<GuildMemberAdd>,
) -> kido::Result {
    let (Some(guild), Some(user)) = (member.guild_id, &member.user) else {
        return Ok(());
    };
    let guild = client.http().get_guild(guild).await?;
    if let Some(channel) = guild.system_channel_id {
        let text = format!("Welcome, {}!", user.mention());
        channel.send(&client, text).await?;
    }
    Ok(())
}
// #endregion

fn bot(token: &str) -> kido::client::ClientBuilder<()> {
    // #region register
    Client::builder(token).event(welcome)
    // #endregion
}

fn message_content(token: &str) -> kido::client::ClientBuilder<()> {
    // #region intents
    Client::builder(token).intents(Intents::MESSAGE_CONTENT).event(
        |_: Client, message: Arc<MessageCreate>| async move {
            println!("{} characters", message.content.len());
            Ok(())
        },
    )
    // #endregion
}

mod old {
    use kido::client::ClientBuilder;
    // #region old
    use std::sync::Arc;

    use kido::cache::{Caching, InMemory, Old, Policy};
    use kido::prelude::*;

    async fn edited<S: State>(
        client: Client<S>,
        new: Arc<MessageUpdate>,
        old: Old<Message>,
    ) -> kido::Result {
        const LOG: ChannelId = ChannelId::new(123456789012345678);
        let Some(old) = old.get() else { return Ok(()) };
        if old.content != new.content {
            let text =
                format!("Before: {}\nAfter: {}", old.content, new.content);
            LOG.send(&client, text).await?;
        }
        Ok(())
    }

    fn bot(token: &str) -> ClientBuilder<()> {
        let messages = Caching::new(InMemory)
            .keep::<Message>(Policy::new().limit(10_000));
        Client::builder(token)
            .intents(Intents::MESSAGE_CONTENT)
            .cache(messages)
            .event_with_old(edited)
    }
    // #endregion
}

mod changed {
    use kido::client::ClientBuilder;
    // #region changed
    use std::sync::Arc;

    use kido::cache::{Caching, InMemory, Old, Policy, Projection};
    use kido::prelude::*;
    use serde::{Deserialize, Serialize};

    #[derive(Clone, PartialEq, Serialize, Deserialize)]
    struct Nick(Option<String>);

    impl Projection for Nick {
        type Of = Member;

        fn project(member: &Member) -> Self {
            Self(member.nick.clone())
        }
    }

    async fn renamed<S: State>(
        _: Client<S>,
        member: Arc<GuildMemberUpdate>,
        old: Old<Nick>,
    ) -> kido::Result {
        let before = old.get().and_then(|old| old.0.as_deref());
        println!("{before:?} is now {:?}", member.nick);
        Ok(())
    }

    fn bot(token: &str) -> ClientBuilder<()> {
        let nicks = Caching::new(InMemory).keep::<Nick>(Policy::new());
        Client::builder(token).cache(nicks).event_if_changed(renamed)
    }
    // #endregion
}

mod order {
    use std::sync::Arc;
    use std::time::Duration;

    use kido::client::ClientBuilder;
    use kido::prelude::*;

    async fn log_voice<S: State>(
        _: Client<S>,
        _: Arc<VoiceStateUpdate>,
    ) -> kido::Result {
        Ok(())
    }

    fn ordered(bot: ClientBuilder<()>) -> ClientBuilder<()> {
        // #region ordered
        bot.event_ordered(
            |state: &VoiceStateUpdate| state.user_id,
            log_voice,
        )
        // #endregion
    }

    // #region grouped
    async fn welcome_all<S: State>(
        client: Client<S>,
        _: Option<GuildId>,
        members: Vec<Arc<GuildMemberAdd>>,
    ) -> kido::Result {
        const LOBBY: ChannelId = ChannelId::new(123456789012345678);
        let text = format!("Welcome to our {} new members!", members.len());
        LOBBY.send(&client, text).await?;
        Ok(())
    }

    fn grouped(bot: ClientBuilder<()>) -> ClientBuilder<()> {
        let time = Duration::from_secs(10);
        bot.event_grouped(
            time,
            |new: &GuildMemberAdd| new.guild_id,
            welcome_all,
        )
    }
    // #endregion
}

mod actor {
    // #region actor
    use std::sync::Arc;

    use kido::prelude::*;

    async fn banned<S: State>(
        client: Client<S>,
        ban: Arc<GuildBanAdd>,
        entry: Option<AuditLogEntry>,
    ) -> kido::Result {
        const LOG: ChannelId = ChannelId::new(123456789012345678);
        let by = entry.as_ref().and_then(|entry| entry.user_id);
        let by = by.map_or("somebody".into(), |id| id.mention());
        let text = format!("{} was banned by {by}", ban.user.mention());
        LOG.send(&client, text).await?;
        Ok(())
    }

    fn bot(token: &str) -> kido::client::ClientBuilder<()> {
        Client::builder(token).event_with_actor(banned)
    }
    // #endregion
}

mod own {
    // #region own
    use std::sync::Arc;

    use kido::app_event::AppEvent;
    use kido::prelude::*;

    struct LevelUp {
        user: UserId,
        level: u32,
    }

    impl AppEvent for LevelUp {
        const NAME: &'static str = "level_up";
    }

    async fn congratulate<S: State>(
        client: Client<S>,
        event: Arc<LevelUp>,
    ) -> kido::Result {
        let text = format!("You reached level {}!", event.level);
        event.user.dm(&client, text).await?;
        Ok(())
    }

    fn bot(token: &str) -> kido::client::ClientBuilder<()> {
        Client::builder(token).app_event(congratulate)
    }

    fn level_up<S: State>(client: &Client<S>, user: UserId) {
        client.emit(LevelUp { user, level: 2 });
    }
    // #endregion
}

mod guilds {
    // #region joined
    use std::sync::Arc;

    use kido::app_event::GuildJoined;
    use kido::prelude::*;

    async fn joined<S: State>(
        client: Client<S>,
        event: Arc<GuildJoined>,
    ) -> kido::Result {
        if let Some(channel) = event.guild.system_channel_id {
            channel.send(&client, "Thanks for having me!").await?;
        }
        Ok(())
    }
    // #endregion
}

mod invites {
    // #region invites
    use std::sync::Arc;

    use kido::invites::{InviteTracker, InviteUsed, Via};
    use kido::prelude::*;

    async fn came<S: State>(
        _: Client<S>,
        event: Arc<InviteUsed>,
    ) -> kido::Result {
        if let Via::Invite(invite) = &event.via {
            println!("somebody came with {}", invite.code);
        }
        Ok(())
    }

    fn bot(token: &str) -> kido::client::ClientBuilder<()> {
        Client::builder(token).plugin(InviteTracker).app_event(came)
    }
    // #endregion
}
