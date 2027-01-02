//! Tasks, jobs, settings and locks: what outlives a restart and is shared by several processes.

#![allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "a failure here is a failed test")]

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kido::client::{ClientBuilder, Running};
use kido::clock::Clock;
use kido::cluster::Cluster;
use kido::jobs::{Job, JobEnded, JobState};
use kido::prelude::*;
use kido::schedule::{Every, Task};
use kido::settings::Settings;
use kido::storage::InMemoryStorage;
use kido_core::cluster::conformance::TestHub;
use kido_test::TestDiscord;
use serde::{Deserialize, Serialize};
use tokio::time::{sleep, timeout};

const DAY: Duration = Duration::from_secs(24 * 60 * 60);

/// What happened, for all bots of a test.
type Log = Arc<Mutex<Vec<String>>>;

#[derive(Clone)]
struct Setup {
    discord: Arc<TestDiscord>,
    storage: Arc<InMemoryStorage>,
    clock: Clock,
    hub: TestHub,
    log: Log,
}

impl Setup {
    async fn new() -> Self {
        Self {
            discord: TestDiscord::start().await.into(),
            storage: Arc::default(),
            clock: Clock::manual("2027-01-02T10:00:00Z".parse().unwrap()),
            hub: TestHub::new(),
            log: Log::default(),
        }
    }

    async fn bot(&self) -> Running<Log> {
        self.bot_with(|bot| bot).await
    }

    async fn bot_with(&self, set: impl FnOnce(ClientBuilder<Log>) -> ClientBuilder<Log>) -> Running<Log> {
        let bot = Client::builder(self.discord.token())
            .api_url(self.discord.url())
            .state(self.log.clone())
            .gateway(false)
            .storage(self.storage.clone())
            .clock(self.clock.clone())
            .cluster(Cluster::new(self.hub.clone()))
            .task::<Remind>()
            .job::<Count>()
            .every("daily", Every::day(12, 0), async |client| note(&client, "daily"))
            .app_event(async |client, event: Arc<JobEnded>| note(&client, format!("ended {:?}", event.status)));
        set(bot).start().await.unwrap()
    }

    fn log(&self) -> Vec<String> {
        self.log.lock().unwrap().clone()
    }

    /// Waits for what happened, and makes sure that nothing else does.
    async fn logs(&self, expected: &[&str]) {
        let arrived = async {
            while self.log().len() < expected.len() {
                sleep(Duration::from_millis(10)).await;
            }
        };
        let _ = timeout(Duration::from_secs(8), arrived).await;
        sleep(Duration::from_millis(100)).await;
        assert_eq!(self.log(), expected);
    }
}

fn note(client: &Client<Log>, text: impl Into<String>) -> kido::Result {
    client.state().lock().unwrap().push(text.into());
    Ok(())
}

#[derive(Serialize, Deserialize, Debug, PartialEq)]
struct Remind {
    text: String,
}

impl Task<Log> for Remind {
    const NAME: &'static str = "remind";
    const ATTEMPTS: u32 = 2;

    async fn run(self, client: Client<Log>) -> kido::Result {
        note(&client, &*self.text)?;
        match self.text.as_str() {
            "fail" => Err("no".into()),
            "hang" => std::future::pending().await,
            _ => Ok(()),
        }
    }
}

fn remind(text: &str) -> Remind {
    Remind { text: text.into() }
}

#[tokio::test]
async fn a_reminder_comes_after_thirty_days() {
    let setup = Setup::new().await;
    let bot = setup.bot().await;
    let tasks = bot.client().tasks::<Remind>();
    tasks.after(30 * DAY, &remind("hello")).await.unwrap();
    let cancelled = tasks.after(DAY, &remind("never")).await.unwrap();
    assert!(tasks.cancel(&cancelled).await.unwrap() && !tasks.cancel(&cancelled).await.unwrap());
    tasks.set("mine", setup.clock.now() + DAY, &remind("too early")).await.unwrap();
    tasks.set("mine", setup.clock.now() + 31 * DAY, &remind("bye")).await.unwrap();
    assert_eq!(tasks.get("mine").await.unwrap(), Some((setup.clock.now() + 31 * DAY, remind("bye"))));
    assert_eq!(tasks.list().await.unwrap().len(), 2);

    setup.clock.advance(DAY * 2);
    setup.logs(&["daily"]).await;
    // Stopping the bot for a month does not lose anything.
    bot.client().stop();
    bot.wait().await.unwrap();
    setup.clock.advance(28 * DAY);
    let bots = [setup.bot().await, setup.bot().await];
    let mut expected = ["daily", "daily", "hello"];
    timeout(Duration::from_secs(5), async {
        while setup.log().len() < 3 {
            sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    sleep(Duration::from_millis(100)).await;
    let mut log = setup.log();
    log.sort();
    expected.sort();
    assert_eq!(log, expected, "both bots share the work");
    bots.iter().for_each(|bot| bot.client().stop());
}

#[tokio::test]
async fn what_fails_is_tried_again() {
    let setup = Setup::new().await;
    let bot = setup.bot().await;
    let tasks = bot.client().tasks::<Remind>();
    tasks.after(Duration::ZERO, &remind("fail")).await.unwrap();
    setup.logs(&["fail"]).await;
    assert_eq!(tasks.list().await.unwrap().len(), 1);
    setup.clock.advance(Duration::from_secs(11));
    setup.logs(&["fail", "fail"]).await;
    assert!(tasks.list().await.unwrap().is_empty(), "two attempts are all");

    // A process that dies leaves its task to the others.
    tasks.after(Duration::ZERO, &remind("hang")).await.unwrap();
    setup.logs(&["fail", "fail", "hang"]).await;
    drop(bot);
    let bot = setup.bot().await;
    setup.logs(&["fail", "fail", "hang"]).await;
    setup.clock.advance(Duration::from_secs(61));
    setup.logs(&["fail", "fail", "hang", "hang"]).await;
    drop(bot);
}

#[derive(Serialize, Deserialize)]
struct Count {
    slow: bool,
}

static COUNTED: AtomicU32 = AtomicU32::new(0);

impl Job<Log> for Count {
    type Item = u32;

    const NAME: &'static str = "count";
    const AT_ONCE: usize = 10;
    const ATTEMPTS: u32 = 1;

    async fn run(&self, _: &Client<Log>, item: &u32) -> kido::Result {
        if self.slow {
            sleep(Duration::from_millis(100)).await;
        }
        COUNTED.fetch_add(1, Ordering::Relaxed);
        if *item == 7 { Err("seven".into()) } else { Ok(()) }
    }
}

#[tokio::test]
async fn a_long_list_is_worked_off() {
    let setup = Setup::new().await;
    let bot = setup.bot().await;
    let jobs = bot.client().jobs::<Count>();
    let id = jobs.start(&Count { slow: false }, &(0..250).collect::<Vec<_>>()).await.unwrap();
    setup.logs(&["ended JobStatus { done: 250, failed: 1, total: 250, state: Finished }"]).await;
    assert_eq!(COUNTED.swap(0, Ordering::Relaxed), 250);
    assert_eq!(jobs.status(&id).await.unwrap().unwrap().done, 250);
    assert!(!jobs.cancel(&id).await.unwrap());

    let id = jobs.start(&Count { slow: true }, &(0..10_000).collect::<Vec<_>>()).await.unwrap();
    while jobs.status(&id).await.unwrap().unwrap().done == 0 {
        sleep(Duration::from_millis(50)).await;
    }
    // Another process goes on where the first one stopped.
    drop(bot);
    let done = COUNTED.swap(0, Ordering::Relaxed) as usize;
    setup.clock.advance(Duration::from_secs(61));
    let bot = setup.bot().await;
    let jobs = bot.client().jobs::<Count>();
    let before = jobs.status(&id).await.unwrap().unwrap().done;
    assert!(before <= done);
    while jobs.status(&id).await.unwrap().unwrap().done == before {
        sleep(Duration::from_millis(50)).await;
    }
    assert!(jobs.cancel(&id).await.unwrap());
    timeout(Duration::from_secs(8), async {
        while setup.log().len() < 2 {
            sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
    let status = jobs.status(&id).await.unwrap().unwrap();
    assert!(status.state == JobState::Cancelled && status.done < 1_000, "{status:?}");
    assert_eq!(jobs.list().await.unwrap().len(), 2);
    setup.clock.advance(DAY * 2);
    while !jobs.list().await.unwrap().is_empty() {
        sleep(Duration::from_millis(20)).await;
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Config {
    prefix: String,
    uses: u32,
}

impl Settings for Config {
    const NAME: &'static str = "config";
}

#[tokio::test]
async fn settings_are_the_same_everywhere() {
    let setup = Setup::new().await;
    let (one, two) = (setup.bot().await, setup.bot().await);
    let guild = GuildId::new(5);
    let (one, two) = (one.client().clone(), two.client().clone());
    // Until both listen to each other.
    sleep(Duration::from_millis(200)).await;
    assert_eq!(two.settings::<Config>(guild).await.unwrap().prefix, "");
    let changed = one.change_settings::<Config>(guild, |config| config.prefix = "?".into()).await.unwrap();
    assert_eq!(changed.prefix, "?");
    assert_eq!(one.settings::<Config>(guild).await.unwrap().prefix, "?");
    timeout(Duration::from_secs(5), async {
        while two.settings::<Config>(guild).await.unwrap().prefix != "?" {
            sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the other process hears of it");
    assert_eq!(two.settings::<Config>(6).await.unwrap().prefix, "", "other servers have their own");

    let count = |client: &Client<Log>| {
        let client = client.clone();
        async move { client.change_settings::<Config>(guild, |config| config.uses += 1).await.unwrap() }
    };
    tokio::join!(count(&one), count(&two), count(&one), count(&two));
    assert_eq!(count(&one).await.uses, 5);
}

#[tokio::test]
async fn only_one_has_a_lock() {
    let setup = Setup::new().await;
    let (one, two) = (setup.bot().await, setup.bot().await);
    let (one, two) = (one.client().clone(), two.client().clone());
    let lock = one.try_lock("import").await.unwrap().unwrap();
    assert!(one.try_lock("import").await.unwrap().is_none() && two.try_lock("import").await.unwrap().is_none());
    assert!(two.try_lock("other").await.unwrap().is_some());
    lock.release().await;
    let lock = two.try_lock("import").await.unwrap().unwrap();
    let waiting = tokio::spawn(async move { one.lock("import").await.unwrap().release().await });
    sleep(Duration::from_millis(100)).await;
    assert!(!waiting.is_finished());
    drop(lock);
    timeout(Duration::from_secs(5), waiting).await.unwrap().unwrap();
}
