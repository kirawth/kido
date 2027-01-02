//! The test server as a web page that looks about like Discord.

use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::header::{CONTENT_SECURITY_POLICY, CONTENT_TYPE, HOST};
use hyper::service::service_fn;
use hyper::{Method, Request, Response};
use hyper_util::rt::{TokioExecutor, TokioIo};
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::task::JoinHandle;

use super::state::{EPHEMERAL, number};
use super::{Answer, Origin, Shown, TestDiscord, User, What};

const PAGE: &str = include_str!("window.html");
/// Scripts only from the page itself, and pictures from anywhere.
const POLICY: &str =
    "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src https:; connect-src 'self'";
/// The page asks again after this time, so that no connection stays open forever.
const LONGEST: Duration = Duration::from_secs(20);
/// How many messages of a channel the page shows.
const MESSAGES: usize = 200;

/// A page to click through a bot, from [`TestDiscord::window`]. It is gone when this is dropped.
pub struct Window {
    url: String,
    server: JoinHandle<()>,
}

impl Window {
    /// Its address, to open in a browser.
    pub fn url(&self) -> &str {
        &self.url
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        self.server.abort();
    }
}

impl TestDiscord {
    /// Opens the server as a web page on this computer, where you write messages, run commands, click buttons and fill
    /// in forms as any user. Port 0 takes a free one.
    ///
    /// Nobody else in the network can open it.
    pub async fn window(&self, port: u16) -> std::io::Result<Window> {
        let listener = TcpListener::bind(("127.0.0.1", port)).await?;
        let address = listener.local_addr()?;
        let discord = Arc::new(self.again());
        let server = tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let discord = discord.clone();
                tokio::spawn(async move {
                    let service = service_fn(move |request| {
                        let discord = discord.clone();
                        async move { Ok::<_, Infallible>(answer(discord, request).await) }
                    });
                    // An error here is a page that was closed.
                    let _ = hyper_util::server::conn::auto::Builder::new(TokioExecutor::new())
                        .serve_connection(TokioIo::new(stream), service)
                        .await;
                });
            }
        });
        Ok(Window { url: format!("http://{address}/"), server })
    }
}

async fn answer(discord: Arc<TestDiscord>, request: Request<Incoming>) -> Response<Full<Bytes>> {
    let respond = |status: u16, kind: &str, body: String| {
        Response::builder()
            .status(status)
            .header(CONTENT_TYPE, kind)
            .header(CONTENT_SECURITY_POLICY, POLICY)
            .body(Full::new(Bytes::from(body)))
            .unwrap()
    };
    // Another website could otherwise reach this through the browser.
    let host = request.headers().get(HOST).and_then(|host| host.to_str().ok()).unwrap_or_default();
    let is_here = ["127.0.0.1", "localhost"].contains(&host.split(':').next().unwrap_or_default());
    let is_page = request.method() == Method::GET || request.headers().contains_key("x-kido-window");
    if !is_here || !is_page {
        return respond(403, "text/plain", "only for the page itself".into());
    }
    let query = request.uri().query().unwrap_or_default().to_owned();
    match (request.method(), request.uri().path()) {
        (&Method::GET, "/") => respond(200, "text/html; charset=utf-8", PAGE.into()),
        (&Method::GET, "/state") => {
            let parameter = |name: &str| {
                query.split('&').find_map(|pair| pair.strip_prefix(name)?.strip_prefix('=')).unwrap_or_default()
            };
            let seen = parameter("seen").parse().unwrap_or_default();
            let connected = parameter("connected") == "true";
            respond(200, "application/json", look(&discord, parameter("as"), (seen, connected)).await.to_string())
        }
        (&Method::POST, "/act") => {
            let body = request.into_body().collect().await.map(|body| body.to_bytes()).unwrap_or_default();
            let wanted: Value = serde_json::from_slice(&body).unwrap_or_default();
            // What Discord would not allow is a panic here, with the reason.
            let changed = discord.clone();
            let result = tokio::spawn(async move { act(&discord, &wanted).await }).await;
            changed.world.changed.send_modify(|version| *version += 1);
            let result = match result {
                Ok(result) => result,
                Err(error) => {
                    let reason = error.into_panic();
                    let text = reason.downcast_ref::<String>().cloned();
                    let text = text.or_else(|| reason.downcast_ref::<&str>().map(|text| (*text).to_owned()));
                    json!({ "error": text })
                }
            };
            respond(200, "application/json", result.to_string())
        }
        _ => respond(404, "text/plain", "there is nothing here".into()),
    }
}

/// What a user sees, as soon as it differs from what the page has seen.
async fn look(discord: &TestDiscord, user: &str, seen: (u64, bool)) -> Value {
    let mut changed = discord.world.changed.subscribe();
    let end = tokio::time::Instant::now() + LONGEST;
    let (version, connected) = loop {
        let now = (*changed.borrow_and_update(), discord.sessions.connected() > 0);
        if now != seen || tokio::time::Instant::now() > end {
            break now;
        }
        // Nothing tells when the bot comes and goes.
        let _ = tokio::time::timeout(Duration::from_millis(250), changed.changed()).await;
    };
    let state = discord.world.lock();
    let user = if state.users.contains_key(user) { user } else { &state.owner };
    let is_visible = |message: &&Value| {
        let id = message["id"].as_str().unwrap_or_default();
        number(&message["flags"]) & EPHEMERAL == 0 || state.seen_by.get(id).is_some_and(|owner| owner == user)
    };
    let is_here = |channel: &&Value| match channel["recipients"].as_array() {
        Some(others) => others.iter().any(|other| other["id"] == *user),
        None => channel["type"] != 1,
    };
    let channels: Vec<_> = state
        .channels
        .values()
        .filter(is_here)
        .map(|channel| {
            let messages = state.messages.values().filter(|message| message["channel_id"] == channel["id"]);
            let mut last: Vec<_> = messages.rev().filter(is_visible).take(MESSAGES).cloned().collect();
            last.reverse();
            let permissions =
                if channel["type"] == 1 { u64::MAX } else { state.permissions(user, channel["id"].as_str().unwrap()) };
            let commands = state.commands.iter().filter(|command| {
                super::slash::is_shown(command, permissions, channel["type"] != 1)
            });
            let commands: Vec<_> = commands.cloned().collect();
            json!({ "id": channel["id"], "name": channel["name"], "type": channel["type"], "messages": last, "commands": commands })
        })
        .collect();
    json!({
        "version": version, "connected": connected, "me": user, "channels": channels,
        "users": state.users.values().collect::<Vec<_>>(), "roles": state.roles.values().collect::<Vec<_>>(),
        "members": state.members,
    })
}

/// Does something for a user. Waits for forms and suggestions, which only this page gets.
async fn act(discord: &TestDiscord, wanted: &Value) -> Value {
    let field = |name: &str| wanted[name].as_str().unwrap_or_default();
    if field("do") == "join" {
        return json!({ "user": discord.user(field("name")).id });
    }
    let channel = field("channel").to_owned();
    let in_guild = discord.world.lock().channels[&channel]["type"] != 1;
    let user = User { discord, id: field("as").to_owned(), channel, in_guild };
    let message = |id: &str| discord.world.lock().messages.get(id).cloned();
    let from = |what| Answer {
        user: user.clone(),
        index: 0,
        shown: Shown { origin: Origin::Channel(String::new()), what },
        source: message(field("message")),
    };
    let picks: Vec<&str> = wanted["picks"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    let answer = match field("do") {
        "write" => {
            user.writes(field("text")).await;
            return json!({});
        }
        "suggest" => return json!({ "choices": user.types(field("text")).await }),
        "slash" => user.slash(field("text")).await,
        "user" => user.on_user(field("command"), field("name")).await,
        "message" => user.on_message(field("command"), field("message")).await,
        "click" => user.click(&from(What::Message(field("message").into())), field("id")).await,
        "select" => user.select(&from(What::Message(field("message").into())), field("id"), &picks).await,
        "submit" => {
            let inputs = wanted["inputs"].as_object().cloned().unwrap_or_default();
            let inputs: Vec<(&str, &str)> =
                inputs.iter().filter_map(|(name, value)| Some((name.as_str(), value.as_str()?))).collect();
            user.submit(&from(What::Form(wanted["form"].clone())), &inputs).await
        }
        other => panic!("the page cannot do `{other}`"),
    };
    match &answer.shown.what {
        What::Form(form) => json!({ "form": form, "message": answer.source.as_ref().map(|message| &message["id"]) }),
        _ => json!({}),
    }
}
