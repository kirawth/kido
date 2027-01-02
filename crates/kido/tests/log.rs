//! What the log says: who did what where, and what took long.

#![allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "a failure here is a failed test")]

mod support;

use std::cell::RefCell;
use std::fmt::{Debug, Write};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use kido::model::event::MessageCreate;
use kido::monitor::timed;
use kido::prelude::*;
use serde_json::json;
use support::*;
use tokio::time::sleep;
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Metadata, Subscriber};

static SPANS: Mutex<Vec<String>> = Mutex::new(Vec::new());
static LINES: Mutex<Vec<String>> = Mutex::new(Vec::new());
static NEXT: AtomicU64 = AtomicU64::new(1);
thread_local! { static INSIDE: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) }; }

/// Writes lines as `span{field=value}: message`.
struct Log;

struct Fields(String);

impl Visit for Fields {
    fn record_debug(&mut self, field: &Field, value: &dyn Debug) {
        write!(self.0, " {}={value:?}", field.name()).unwrap();
    }
}

impl Subscriber for Log {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        metadata.target().starts_with("kido") || metadata.target().starts_with("log")
    }

    fn new_span(&self, span: &Attributes<'_>) -> Id {
        let mut fields = Fields(span.metadata().name().to_owned());
        span.record(&mut fields);
        SPANS.lock().unwrap().push(fields.0);
        Id::from_u64(NEXT.fetch_add(1, Ordering::Relaxed))
    }

    fn record(&self, span: &Id, values: &Record<'_>) {
        let mut fields = Fields(String::new());
        values.record(&mut fields);
        SPANS.lock().unwrap()[span.into_u64() as usize - 1] += &fields.0;
    }

    fn record_follows_from(&self, _: &Id, _: &Id) {}

    fn event(&self, event: &Event<'_>) {
        let mut line = Fields(String::new());
        event.record(&mut line);
        let spans = SPANS.lock().unwrap();
        let inside =
            INSIDE.with_borrow(|inside| inside.iter().map(|id| spans[*id as usize - 1].clone()).collect::<Vec<_>>());
        LINES.lock().unwrap().push(format!("{}:{}", inside.join(" > "), line.0));
    }

    fn enter(&self, span: &Id) {
        INSIDE.with_borrow_mut(|inside| inside.push(span.into_u64()));
    }

    fn exit(&self, _: &Id) {
        INSIDE.with_borrow_mut(|inside| inside.pop());
    }
}

/// Takes its time
#[derive(Command)]
struct Act {
    /// How
    how: String,
}

impl<S: State> Run<S> for Act {
    async fn run(self, ctx: Context<S>) -> kido::Result {
        tracing::info!("in the handler");
        match self.how.as_str() {
            "fail" => return Err("as told".into()),
            "slow" => timed("database", sleep(Duration::from_millis(400))).await,
            _ => {
                let mut clicks = ctx.client().collect_clicks(Duration::from_millis(400), |_| true);
                while clicks.next().await.is_some() {}
            }
        }
        ctx.reply("done").await?;
        Ok(())
    }
}

fn line(part: &str) -> Option<String> {
    LINES.lock().unwrap().iter().find(|line| line.contains(part)).cloned()
}

#[tokio::test]
async fn lines_say_who_did_what_where_and_what_was_slow() {
    tracing::subscriber::set_global_default(Log).unwrap();
    let builder = Client::builder(token()).command::<Act>().slow_after(Duration::from_millis(300)).event(
        |_, _: std::sync::Arc<MessageCreate>| async {
            tracing::info!("at once");
            sleep(Duration::from_millis(1)).await;
            tracing::info!("later");
            Ok(())
        },
    );
    let mut bot = start(builder).await;
    for how in ["slow", "wait", "fail"] {
        let id = bot.command("act", json!([{ "name": "how", "type": 3, "value": how }])).await;
        bot.response(&id).await;
    }
    bot.say("a secret text").await;
    for _ in 0..200 {
        if line("later").is_some() && line("as told").is_some() {
            break;
        }
        sleep(Duration::from_millis(5)).await;
    }
    bot.stop().await;

    let handler = format!("handler name=\"act\" user={MIA} guild={GUILD} shard=0");
    assert_eq!(line("in the handler").unwrap(), format!("{handler}: message=in the handler"));
    for part in ["at once", "later"] {
        assert_eq!(line(part).unwrap(), format!("event name=\"MESSAGE_CREATE\" shard=0: message={part}"));
    }
    let failed = line("as told").unwrap();
    assert!(failed.starts_with(&handler) && failed.contains(" code=ERR-"), "{failed}");

    // Only one of them is the bot's fault.
    let slow: Vec<_> = LINES.lock().unwrap().iter().filter(|line| line.contains("message=took")).cloned().collect();
    assert_eq!(slow.len(), 1, "{slow:?}");
    assert!(slow[0].starts_with(&format!("{handler}: message=took 0.")), "{slow:?}");
    for part in ["checks 0 ms", "1 requests", "POST /interactions/", "database 4"] {
        assert!(slow[0].contains(part), "{part} is missing in {slow:?}");
    }
    let spans = SPANS.lock().unwrap();
    assert!(spans.iter().any(|span| span == "part name=\"database\""));
    let sent = "request method=POST route=/interactions/{interaction_id}/{interaction_token}/callback status=204";
    assert!(spans.iter().any(|span| span == sent), "{spans:?}");
    // Neither the token nor what people write is in any of it.
    for text in spans.iter().chain(&*LINES.lock().unwrap()) {
        assert!(!text.contains(token()) && !text.contains("secret") && !text.contains("token100"), "{text}");
    }
}
