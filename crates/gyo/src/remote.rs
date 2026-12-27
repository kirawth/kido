//! Runs input in the other processes of a bot.

use std::panic::AssertUnwindSafe;
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures_util::FutureExt;
use kido::Result;
use kido::client::Client;
use kido::model::UserId;
use serde_json::{Value, json};
use tokio::time::timeout;

use crate::audit::{AuditEntry, Outcome};
use crate::console::Console;
use crate::explore::{DEEPEST, show};
use crate::lock;
use crate::mode::{Body, Cancel, ModeContext, Output, describe};
use crate::parse::{self, Flags};
use crate::session::{Place, Sessions};
use crate::text::{duration, truncate};

/// What the processes call each other's questions.
pub(crate) const TOPIC: &str = "gyo";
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

fn field<'a>(message: &'a Value, name: &str) -> &'a str {
    message.get(name).and_then(Value::as_str).unwrap_or_default()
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
    let question = json!({
        "run": ctx.session.id, "only": only, "mode": mode, "text": ctx.session.state().raw,
        "user": ctx.session.owner, "channel": ctx.session.channel, "guild": ctx.session.guild,
    });
    let answers = tokio::select! {
        answers = peers.ask(TOPIC, question, PATIENCE) => answers?,
        () = ctx.stopped() => {
            // They stop on their own after a while if this gets lost.
            peers.ask(TOPIC, json!({ "stop": ctx.session.id }), Duration::from_secs(1)).await?;
            return Ok(Output::code("Stopped.").failed());
        }
    };

    let (mut sections, mut failed) = (Vec::new(), false);
    for process in processes.iter().filter(|process| only.as_ref().is_none_or(|only| *only == process.id)) {
        let answer = answers.iter().find(|(id, _)| *id == process.id).map(|(_, answer)| answer);
        let (state, text) = match answer {
            None => ("❌ no answer".to_owned(), ""),
            Some(Err(error)) => ("❌".to_owned(), error.as_str()),
            Some(Ok(answer)) => {
                let took = answer.get("took").and_then(Value::as_u64).unwrap_or_default();
                let mark = if answer.get("ok") == Some(&Value::Bool(true)) { "✅" } else { "❌" };
                (format!("{mark} {}", duration(Duration::from_millis(took))), field(answer, "output"))
            }
        };
        failed |= !state.starts_with('✅');
        let shards: Vec<_> = process.shards.iter().map(|shard| shard.id.to_string()).collect();
        let shards = if shards.is_empty() { String::new() } else { format!(" · shards {}", shards.join(" ")) };
        sections.push(format!("── {}{shards} · {state}\n{text}", process.id));
    }
    let output =
        Output::code(sections.join("\n\n")).status(format!("{} of {} processes", answers.len(), sections.len()));
    Ok(if failed { output.failed() } else { output })
}

/// Answers another process of the bot. What it asks is signed with the bot's token, but the user is checked
/// here as well.
pub(crate) async fn answer<S: Send + Sync + 'static>(
    console: Arc<Console<S>>,
    client: Client<S>,
    question: Value,
) -> Result<Value> {
    if let Some(run) = question.get("stop").and_then(Value::as_str) {
        if let Some(cancel) = lock(&console.remote_runs).get(run) {
            cancel.cancel();
        }
        return Ok(Value::Null);
    }
    let only = question.get("only").and_then(Value::as_str);
    if only.is_some_and(|only| client.peers().is_none_or(|me| me.id() != only)) {
        return Ok(Value::Null);
    }
    let user: UserId = field(&question, "user").parse()?;
    if !console.is_owner(client.http(), user).await {
        console.audit(AuditEntry { outcome: Outcome::Denied, ..AuditEntry::new("denied", user) });
        return Err("this process does not count the user as an owner".into());
    }
    let Some(mode) = console.modes.get(field(&question, "mode")) else {
        return Err("this process has no such mode".into());
    };

    let input = parse::input(field(&question, "text"), |word| Some(console.modes.get(word)?.name.clone()));
    let cancel = Cancel::default();
    // Nothing is shown here, so nobody finds this session.
    let (channel, guild) = (field(&question, "channel").parse()?, field(&question, "guild").parse().ok());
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
    let run = field(&question, "run").to_owned();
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
    let took = started.elapsed().as_millis() as u64;
    let ok = output.outcome == Outcome::Ok;
    console.audit(entry);
    Ok(json!({ "ok": ok, "took": took, "output": truncate(&hide(&shown), LONGEST) }))
}

/// Takes a run out of the list.
struct Forget<'a, S>(&'a Console<S>, String);

impl<S> Drop for Forget<'_, S> {
    fn drop(&mut self) {
        lock(&self.0.remote_runs).remove(&self.1);
    }
}
