//! Runs input in the other processes of a bot.

use std::panic::AssertUnwindSafe;
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures_util::FutureExt;
use kido::Result;
use kido::client::Client;
use kido::cluster::{AskError, HubError, Question};
use kido::model::{ChannelId, GuildId, UserId};
use serde::{Deserialize, Serialize};
use tokio::time::timeout;

use crate::audit::{AuditEntry, Outcome};
use crate::console::Console;
use crate::explore::{DEEPEST, show};
use crate::lock;
use crate::mode::{Body, Cancel, ModeContext, Output, describe};
use crate::parse::{self, Flags};
use crate::session::{Place, Sessions};
use crate::text::{duration, truncate};

/// What the processes ask each other.
#[derive(Serialize, Deserialize)]
pub(crate) enum Remote {
    Run(Box<Input>),
    /// Ends the run with this ID.
    Stop(String),
}

/// An input to run, and where it came from.
#[derive(Serialize, Deserialize)]
pub(crate) struct Input {
    run: String,
    mode: String,
    text: String,
    user: UserId,
    channel: ChannelId,
    guild: Option<GuildId>,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct Ran {
    ok: bool,
    took: Duration,
    output: String,
}

impl Question for Remote {
    const NAME: &'static str = "gyo";
    type Answer = Option<Ran>;
}

/// How long to wait for the slowest process.
const PATIENCE: Duration = Duration::from_secs(60);
/// The other processes stop a little earlier, so that they can still say so.
const TIME_LIMIT: Duration = Duration::from_secs(55);
/// Most characters of output from each process.
const LONGEST: usize = 100_000;

/// Which processes run an input.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Target {
    All,
    /// The one whose ID starts with this.
    One(String),
}

impl Target {
    /// Reads `--all` and `--on=<process>`.
    pub fn of(flags: &Flags) -> Option<Self> {
        let one = flags.value("on").map(|id| Self::One(id.to_lowercase()));
        one.or_else(|| flags.is_on("all").then_some(Self::All))
    }
}

/// Runs the input of a context in other processes and puts together what they say.
pub(crate) async fn ask<S: Send + Sync + 'static>(ctx: ModeContext<S>, mode: &str, target: Target) -> Result<Output> {
    let Some(peers) = ctx.client.peers() else {
        return Ok(Output::code("The bot runs in this process alone, so --all and --on have no meaning.").failed());
    };
    let processes = peers.list().await?;
    let only = match &target {
        Target::All => None,
        Target::One(start) => {
            let mut matching = processes.iter().filter(|process| process.id.starts_with(start.as_str()));
            match (matching.next(), matching.next()) {
                (Some(process), None) => Some(process.id.clone()),
                _ => return Ok(Output::code("There is no such process. `processes` lists them.").failed()),
            }
        }
    };
    let question = Remote::Run(Box::new(Input {
        run: ctx.session.id.clone(),
        mode: mode.to_owned(),
        text: ctx.session.state().raw.clone(),
        user: ctx.session.owner,
        channel: ctx.session.channel,
        guild: ctx.session.guild,
    }));
    let asked = async {
        Ok::<_, HubError>(match &only {
            Some(only) => vec![(only.clone(), peers.ask_one(only, &question, PATIENCE).await)],
            None => peers.ask(&question, PATIENCE).await?,
        })
    };
    let answers = tokio::select! {
        answers = asked => answers?,
        () = ctx.stopped() => {
            // They stop on their own after a while if this gets lost.
            peers.ask(&Remote::Stop(ctx.session.id.clone()), Duration::from_secs(1)).await?;
            return Ok(Output::code("Stopped.").failed());
        }
    };

    let (mut sections, mut failed, mut answered) = (Vec::new(), false, 0);
    for process in processes.iter().filter(|process| only.as_ref().is_none_or(|only| *only == process.id)) {
        let answer = answers.iter().find(|(id, _)| *id == process.id).map(|(_, answer)| answer);
        let (state, text) = match answer {
            None | Some(Ok(None) | Err(AskError::NoAnswer)) => ("❌ no answer".to_owned(), String::new()),
            Some(Err(error)) => ("❌".to_owned(), error.to_string()),
            Some(Ok(Some(Ran { ok, took, output }))) => {
                answered += 1;
                (format!("{} {}", if *ok { "✅" } else { "❌" }, duration(*took)), output.clone())
            }
        };
        failed |= !state.starts_with('✅');
        let shards: Vec<_> = process.shards.iter().map(|shard| shard.id.to_string()).collect();
        let shards = if shards.is_empty() { String::new() } else { format!(" · shards {}", shards.join(" ")) };
        sections.push(format!("── {}{shards} · {state}\n{text}", process.id));
    }
    let output = Output::code(sections.join("\n\n")).status(format!("{answered} of {} processes", sections.len()));
    Ok(if failed { output.failed() } else { output })
}

/// Answers another process of the bot. What it asks is signed with the bot's token, but the user is checked
/// here as well.
pub(crate) async fn answer<S: Send + Sync + 'static>(
    console: Arc<Console<S>>,
    client: Client<S>,
    question: Remote,
) -> Result<Option<Ran>> {
    let Input { run, mode, text, user, channel, guild } = match question {
        Remote::Run(input) => *input,
        Remote::Stop(run) => {
            if let Some(cancel) = lock(&console.remote_runs).get(&run) {
                cancel.cancel();
            }
            return Ok(None);
        }
    };
    if !console.is_owner(client.http(), user).await {
        console.audit(AuditEntry { outcome: Outcome::Denied, ..AuditEntry::new("denied", user) });
        return Err("this process does not count the user as an owner".into());
    }
    let Some(mode) = console.modes.get(&mode) else {
        return Err("this process has no such mode".into());
    };

    let input = parse::input(&text, |word| Some(console.modes.get(word)?.name.clone()));
    let cancel = Cancel::default();
    // Nothing is shown here, so nobody finds this session.
    let session = Sessions::default().create(user, channel, guild, None, Place::default());
    let mut entry = AuditEntry::new("remote", user);
    (entry.mode, entry.input_length) = (Some(mode.name.clone()), input.body.len());
    let context = ModeContext {
        console: console.clone(),
        client: client.clone(),
        session,
        input: input.body,
        flags: input.flags,
        cancel: cancel.clone(),
        editor: Arc::default(),
    };
    lock(&console.remote_runs).insert(run.clone(), cancel.clone());
    let _forget = Forget(&console, run);
    let started = Instant::now();
    let work = AssertUnwindSafe((mode.run)(context)).catch_unwind();
    tokio::pin!(work);
    let result = tokio::select! {
        result = &mut work => Some(result),
        () = tokio::time::sleep(TIME_LIMIT) => {
            cancel.cancel();
            timeout(Duration::from_secs(2), &mut work).await.ok()
        }
        () = client.stopping() => None,
    };
    let output = match result {
        None => Output::code("It did not stop in time.").failed(),
        Some(Err(_)) => Output::code("the mode panicked").failed(),
        Some(Ok(result)) => result.unwrap_or_else(|error| Output::code(describe(&error)).failed()),
    };
    let hide = |text: &str| console.redactor.redact(text).into_owned();
    let shown = match output.body {
        Body::Code(text) | Body::Markdown(text) => text,
        Body::Value { value, printed } => {
            let value = show(&value, DEEPEST, hide);
            if printed.is_empty() { value } else { format!("{printed}\n{value}") }
        }
    };
    (entry.outcome, entry.duration) = (output.outcome, Some(started.elapsed()));
    let took = started.elapsed();
    let ok = output.outcome == Outcome::Ok;
    console.audit(entry);
    Ok(Some(Ran { ok, took, output: truncate(&hide(&shown), LONGEST) }))
}

/// Takes a run out of the list.
struct Forget<'a, S>(&'a Console<S>, String);

impl<S> Drop for Forget<'_, S> {
    fn drop(&mut self) {
        lock(&self.0.remote_runs).remove(&self.1);
    }
}
