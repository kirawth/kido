//! A Lavalink server that plays nothing and writes down what it is asked.

use std::collections::BTreeMap;
use std::convert::Infallible;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use bytes::Bytes;
use futures_util::{SinkExt, StreamExt};
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::sync::mpsc;
use tokio::task::JoinSet;
use tokio::time::timeout;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::handshake::derive_accept_key;
use tokio_tungstenite::tungstenite::protocol::Role;

pub const PASSWORD: &str = "secret";

/// A request that the server got.
#[derive(Debug)]
pub struct Asked {
    pub method: Method,
    pub path: String,
    pub body: Value,
}

#[derive(Default)]
struct State {
    /// The players that it knows, as last set.
    players: BTreeMap<String, Value>,
    session: Option<String>,
    /// To the bot, if it is connected.
    socket: Option<mpsc::UnboundedSender<Value>>,
    /// What the bot has missed.
    missed: Vec<Value>,
    sessions: u32,
    /// Whether it waits for the bot when the connection is gone.
    waits: bool,
}

pub struct FakeNode {
    address: SocketAddr,
    state: Arc<Mutex<State>>,
    asked: mpsc::UnboundedReceiver<Asked>,
    log: mpsc::UnboundedSender<Asked>,
    server: JoinSet<()>,
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap()
}

pub fn track(name: &str) -> Value {
    json!({
        "encoded": name,
        "info": {
            "identifier": name, "isSeekable": true, "author": "somebody", "length": 180_000, "isStream": false,
            "position": 0, "title": name, "uri": null, "artworkUrl": null, "isrc": null, "sourceName": "http",
        },
        "pluginInfo": {},
        "userData": {},
    })
}

impl FakeNode {
    pub async fn start() -> Self {
        let (log, asked) = mpsc::unbounded_channel();
        let address = "127.0.0.1:0".parse().unwrap();
        let mut node = Self { address, state: Arc::default(), asked, log, server: JoinSet::new() };
        node.go_up().await;
        node
    }

    pub fn url(&self) -> String {
        format!("http://{}", self.address)
    }

    /// Crashes. Nothing is left of it.
    pub async fn go_down(&mut self) {
        self.server.shutdown().await;
        let sessions = lock(&self.state).sessions;
        *lock(&self.state) = State { sessions, ..State::default() };
    }

    /// Starts at the same address as before.
    pub async fn go_up(&mut self) {
        while self.asked.try_recv().is_ok() {}
        let listener = TcpListener::bind(self.address).await.unwrap();
        self.address = listener.local_addr().unwrap();
        let (state, log) = (self.state.clone(), self.log.clone());
        self.server.spawn(async move {
            let mut connections = JoinSet::new();
            loop {
                let (stream, _) = listener.accept().await.unwrap();
                let (state, log) = (state.clone(), log.clone());
                connections.spawn(async move {
                    // Sockets end with the server.
                    let (sockets, mut upgraded) = mpsc::unbounded_channel();
                    let service = service_fn(|request| answer(request, &state, &log, &sockets));
                    let serve = hyper::server::conn::http1::Builder::new()
                        .serve_connection(TokioIo::new(stream), service)
                        .with_upgrades();
                    let _ = serve.await;
                    if let Ok(upgrade) = upgraded.try_recv() {
                        talk(upgrade, &state).await;
                    }
                });
            }
        });
    }

    /// Sends something to the bot, or keeps it until the bot is back.
    pub fn say(&self, message: Value) {
        let mut state = lock(&self.state);
        let sent = state.socket.as_ref().is_some_and(|socket| socket.send(message.clone()).is_ok());
        if !sent {
            state.missed.push(message);
        }
    }

    /// Something that happens to the track that plays.
    pub fn event(&self, kind: &str, name: &str, more: Value) {
        let playing = self.player().unwrap()["track"].clone();
        assert_eq!(playing["encoded"], name);
        let mut track = track(name);
        // A real server adds the position.
        track["encoded"] = format!("{name}+").into();
        track["userData"] = playing["userData"].clone();
        let mut event = json!({ "op": "event", "type": kind, "guildId": "5", "track": track });
        event.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        self.say(event);
    }

    /// Ends the track that plays, as if it were over.
    pub fn finish(&self, name: &str) {
        self.event("TrackEndEvent", name, json!({ "reason": "finished" }));
        if let Some(player) = lock(&self.state).players.get_mut("5") {
            player["track"] = Value::Null;
        }
    }

    /// Whether the bot is connected.
    pub async fn wait_until_connected(&self) {
        while lock(&self.state).socket.is_none() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    /// The next request about a player.
    pub async fn next(&mut self, method: Method) -> Asked {
        let find = async {
            loop {
                let asked = self.asked.recv().await.unwrap();
                if asked.method == method && asked.path.contains("/players/") {
                    return asked;
                }
            }
        };
        timeout(Duration::from_secs(10), find).await.unwrap()
    }

    /// The next message that says what to play.
    pub async fn next_track(&mut self) -> Value {
        loop {
            let asked = self.next(Method::PATCH).await;
            if asked.body.get("track").is_some() {
                return asked.body;
            }
        }
    }

    pub fn player(&self) -> Option<Value> {
        lock(&self.state).players.get("5").cloned()
    }
}

fn reply(status: StatusCode, body: &Value) -> Response<Full<Bytes>> {
    let body = if body.is_null() { String::new() } else { body.to_string() };
    Response::builder().status(status).body(body.into()).unwrap()
}

async fn answer(
    mut request: Request<Incoming>,
    state: &Mutex<State>,
    log: &mpsc::UnboundedSender<Asked>,
    sockets: &mpsc::UnboundedSender<(hyper::upgrade::OnUpgrade, bool)>,
) -> Result<Response<Full<Bytes>>, Infallible> {
    let header = |name| request.headers().get(name).map(|value| value.to_str().unwrap().to_owned());
    if header("Authorization").as_deref() != Some(PASSWORD) {
        return Ok(reply(StatusCode::UNAUTHORIZED, &Value::Null));
    }
    let path = request.uri().path().to_owned();
    if path == "/v4/websocket" {
        assert_eq!(header("User-Id").unwrap(), kido_test::APPLICATION_ID.to_string());
        let accept = derive_accept_key(header("Sec-WebSocket-Key").unwrap().as_bytes());
        let resumed = {
            let mut state = lock(state);
            let resumed = state.session.is_some() && state.session == header("Session-Id");
            if !resumed {
                state.sessions += 1;
                state.session = Some(format!("session-{}", state.sessions));
                state.players.clear();
                state.missed.clear();
            }
            resumed
        };
        sockets.send((hyper::upgrade::on(&mut request), resumed)).unwrap();
        let response = Response::builder().status(StatusCode::SWITCHING_PROTOCOLS).header("Connection", "Upgrade");
        let response = response.header("Upgrade", "websocket").header("Sec-WebSocket-Accept", accept);
        return Ok(response.body(Full::default()).unwrap());
    }
    let query = request.uri().query().unwrap_or_default().to_owned();
    let method = request.method().clone();
    let body = request.into_body().collect().await.unwrap().to_bytes();
    let body = serde_json::from_slice(&body).unwrap_or_default();
    let response = act(&method, &path, &query, &body, &mut lock(state));
    let _ = log.send(Asked { method, path, body });
    Ok(response)
}

fn act(method: &Method, path: &str, query: &str, body: &Value, state: &mut State) -> Response<Full<Bytes>> {
    if path == "/v4/loadtracks" {
        let answer = match query.trim_start_matches("identifier=") {
            "ytsearch%3Atwo%20songs" => json!({ "loadType": "search", "data": [track("one"), track("two")] }),
            "https%3A%2F%2Fexample%2Ecom%2Flist" => json!({
                "loadType": "playlist",
                "data": { "info": { "name": "Mine", "selectedTrack": 1 }, "pluginInfo": {}, "tracks": [track("one"), track("two")] },
            }),
            "https%3A%2F%2Fexample%2Ecom%2Fone" => json!({ "loadType": "track", "data": track("one") }),
            "ytsearch%3Anothing" => json!({ "loadType": "empty", "data": {} }),
            _ => {
                json!({ "loadType": "error", "data": { "message": "it is private", "severity": "common", "cause": "x" } })
            }
        };
        return reply(StatusCode::OK, &answer);
    }
    if path == "/v4/lyrics" {
        let lines = json!([{ "timestamp": 1500, "duration": 1000, "line": "La la", "plugin": {} }]);
        let lyrics = json!({ "sourceName": "x", "provider": "y", "text": "La la", "lines": lines, "plugin": {} });
        return if query == "track=one" {
            reply(StatusCode::OK, &lyrics)
        } else {
            reply(StatusCode::NO_CONTENT, &Value::Null)
        };
    }
    if let Some(waits) = body["resuming"].as_bool() {
        state.waits = waits;
    }
    let Some((_, guild)) = path.split_once("/players/") else { return reply(StatusCode::OK, body) };
    if !path.contains(state.session.as_deref().unwrap()) {
        return reply(StatusCode::NOT_FOUND, &json!({ "message": "Session not found" }));
    }
    match *method {
        Method::DELETE => {
            state.players.remove(guild);
            reply(StatusCode::NO_CONTENT, &Value::Null)
        }
        Method::GET => match state.players.get(guild) {
            Some(player) => reply(StatusCode::OK, player),
            None => reply(StatusCode::NOT_FOUND, &json!({ "message": "Player not found" })),
        },
        _ if body["voice"]["sessionId"] == "unreachable" => {
            reply(StatusCode::INTERNAL_SERVER_ERROR, &json!({ "message": "Failed to connect to voice server" }))
        }
        _ if body["track"]["encoded"] == "broken" => {
            reply(StatusCode::BAD_REQUEST, &json!({ "message": "Invalid track" }))
        }
        _ if body["filters"].get("nonsense").is_some() => {
            reply(StatusCode::BAD_REQUEST, &json!({ "message": "Unknown filter" }))
        }
        _ => {
            let empty = json!({ "track": null, "state": { "time": 0, "position": 0, "connected": true, "ping": 5 } });
            let player = state.players.entry(guild.to_owned()).or_insert(empty);
            player.as_object_mut().unwrap().extend(body.as_object().unwrap().clone());
            if player["track"]["encoded"].is_null() {
                player["track"] = Value::Null;
            }
            reply(StatusCode::OK, player)
        }
    }
}

async fn talk((upgrade, resumed): (hyper::upgrade::OnUpgrade, bool), state: &Mutex<State>) {
    let Ok(stream) = upgrade.await else { return };
    let mut socket = WebSocketStream::from_raw_socket(TokioIo::new(stream), Role::Server, None).await;
    let (sender, mut messages) = mpsc::unbounded_channel();
    {
        let mut state = lock(state);
        let _ = sender.send(json!({ "op": "ready", "resumed": resumed, "sessionId": state.session }));
        state.missed.drain(..).for_each(|message| drop(sender.send(message)));
        state.socket = Some(sender);
    }
    loop {
        tokio::select! {
            Some(message) = messages.recv() => {
                if socket.send(Message::text(message.to_string())).await.is_err() { break }
            }
            message = socket.next() => {
                if !matches!(message, Some(Ok(_))) { break }
            }
        }
    }
    let mut state = lock(state);
    state.socket = None;
    if !state.waits {
        state.session = None;
        state.players.clear();
    }
}
