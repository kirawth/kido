//! The mode `voice`.

use kido::Result;
use kido::handler::State;
use kido::model::GuildId;
use kido::voice::Call;

use crate::mode::{Mode, ModeContext, Output};
use crate::text::{counted, duration, table};

pub(crate) fn mode<S: State>() -> Mode<S> {
    Mode::new("voice", "Show the voice channels the bot is in, or leave one", voice)
        .alias("vc")
        .usage("voice [stop <guild ID> | leave <guild ID>]")
        .example("voice leave 123456789012345678")
}

fn row(call: &Call) -> [String; 8] {
    let stats = call.stats();
    let playing = match call.tracks().as_slice() {
        [] => "-".to_owned(),
        [track, rest @ ..] => {
            let state = format!("{:?}", track.state()).to_lowercase();
            format!("{state} at {}, {} more", duration(track.position()), rest.len())
        }
    };
    [
        call.guild().to_string(),
        call.channel().map_or("connecting".to_owned(), |channel| channel.to_string()),
        call.users().len().to_string(),
        call.latency().map_or("-".to_owned(), duration),
        playing,
        stats.sent.to_string(),
        stats.late.to_string(),
        stats.missing.to_string(),
    ]
}

async fn voice<S: State>(ctx: ModeContext<S>) -> Result<Output> {
    let voice = ctx.client().voice();
    let words: Vec<_> = ctx.input().split_whitespace().collect();
    let (action, guild) = match words.as_slice() {
        [] => {
            let calls = voice.calls();
            let head = ["guild", "channel", "others", "ping", "music", "sent", "late", "missing"];
            let status = counted(calls.len(), "call");
            return Ok(Output::code(table(head, calls.iter().map(row).collect())).status(status));
        }
        [action @ ("stop" | "leave"), guild] => (*action, guild.parse::<GuildId>()),
        _ => return Ok(Output::code("Usage: voice [stop <guild ID> | leave <guild ID>]").failed()),
    };
    let Some(call) = guild.ok().and_then(|guild| voice.call(guild)) else {
        return Ok(Output::code("The bot is in no voice channel there. `voice` lists them.").failed());
    };
    if action == "stop" {
        call.stop();
        return Ok(Output::code("The music has ended."));
    }
    call.leave().await;
    Ok(Output::code("The bot has left."))
}
