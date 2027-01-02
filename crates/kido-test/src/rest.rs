use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::service::service_fn;
use hyper::{HeaderMap, Request, Response};
use hyper_util::rt::{TokioExecutor, TokioIo};
use serde_json::Value;
use tokio::net::TcpListener;
use tokio::sync::Notify;
use tokio::task::JoinHandle;

/// A scripted answer.
#[derive(Clone, Debug)]
pub struct Reply {
    status: u16,
    headers: Vec<(&'static str, String)>,
    body: Bytes,
    delay: Duration,
    /// Cuts the connection instead of answering.
    hang_up: bool,
}

impl Reply {
    /// An answer with a status and no body.
    pub fn status(status: u16) -> Self {
        Self { status, headers: Vec::new(), body: Bytes::new(), delay: Duration::ZERO, hang_up: false }
    }

    /// A successful answer with JSON.
    pub fn json(body: Value) -> Self {
        Self { body: body.to_string().into(), ..Self::status(200) }
    }

    /// Cuts the connection.
    pub fn hang_up() -> Self {
        Self { hang_up: true, ..Self::status(200) }
    }

    /// Sets a JSON body.
    #[must_use]
    pub fn body(mut self, body: Value) -> Self {
        self.body = body.to_string().into();
        self
    }

    /// Adds a header.
    #[must_use]
    pub fn header(mut self, name: &'static str, value: impl ToString) -> Self {
        self.headers.push((name, value.to_string()));
        self
    }

    /// Waits before answering.
    #[must_use]
    pub fn after(mut self, delay: Duration) -> Self {
        self.delay = delay;
        self
    }
}

/// A request the server got.
#[derive(Clone, Debug)]
pub struct Received {
    /// The HTTP method.
    pub method: String,
    /// The path after `/api/v10`, still escaped.
    pub path: String,
    /// The query without `?`.
    pub query: String,
    /// The headers.
    pub headers: HeaderMap,
    /// The raw body.
    pub body: Bytes,
}

impl Received {
    /// The body as JSON, without the random number that Kido gives each message, so that it can be compared.
    pub fn json(&self) -> Value {
        let mut body: Value = serde_json::from_slice(&self.body).unwrap();
        let kidos = |nonce: &str| nonce.len() == 17 && nonce.starts_with('k');
        if body.get("nonce").and_then(Value::as_str).is_some_and(kidos) {
            let body = body.as_object_mut().unwrap();
            body.remove("nonce");
            body.remove("enforce_nonce");
        }
        body
    }

    /// A header as text.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).map(|value| value.to_str().unwrap())
    }
}

type Respond = Box<dyn Fn(&Received) -> Option<Reply> + Send + Sync>;

#[derive(Default)]
struct State {
    /// Answers for the next requests, whatever they are.
    next: Mutex<VecDeque<Reply>>,
    /// Waits this long before every answer.
    delay: Mutex<Duration>,
    respond: Mutex<Option<Arc<Respond>>>,
    once: Mutex<HashMap<String, VecDeque<Reply>>>,
    always: Mutex<HashMap<String, Reply>>,
    received: Mutex<Vec<Received>>,
    arrived: Notify,
}

/// The REST server.
pub struct Rest {
    url: String,
    state: Arc<State>,
    server: JoinHandle<()>,
}

impl Drop for Rest {
    fn drop(&mut self) {
        self.server.abort();
    }
}

impl Rest {
    pub(crate) async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/api/v10", listener.local_addr().unwrap());
        let state = Arc::new(State::default());
        let server = tokio::spawn(serve(listener, state.clone()));
        Self { url, state, server }
    }

    /// Base URL for a REST client.
    pub fn url(&self) -> &str {
        &self.url
    }

    /// Answers the next request to a route. Several calls queue up.
    pub fn once(&self, method: &str, path: &str, reply: Reply) {
        self.state.once.lock().unwrap().entry(format!("{method} {path}")).or_default().push_back(reply);
    }

    /// Answers every request to a route that has nothing queued.
    pub fn always(&self, method: &str, path: &str, reply: Reply) {
        self.state.always.lock().unwrap().insert(format!("{method} {path}"), reply);
    }

    /// Answers the next request, whatever it is. Several calls queue up.
    pub fn next(&self, reply: Reply) {
        self.state.next.lock().unwrap().push_back(reply);
    }

    /// Takes this long for every answer from now on.
    pub fn slow_down(&self, delay: Duration) {
        *self.state.delay.lock().unwrap() = delay;
    }

    /// Answers whatever has nothing queued. `None` leaves it to the other answers.
    pub(crate) fn respond(&self, respond: impl Fn(&Received) -> Option<Reply> + Send + Sync + 'static) {
        *self.state.respond.lock().unwrap() = Some(Arc::new(Box::new(respond)));
    }

    /// Every request so far to a path that ends with `suffix`.
    pub fn received(&self, method: &str, suffix: &str) -> Vec<Received> {
        let received = self.state.received.lock().unwrap();
        received.iter().filter(|request| request.method == method && request.path.ends_with(suffix)).cloned().collect()
    }

    /// Waits for a request to a path that ends with `suffix` and takes it out of the list.
    pub async fn take(&self, method: &str, suffix: &str) -> Received {
        let find = async {
            loop {
                let arrived = self.state.arrived.notified();
                {
                    let mut received = self.state.received.lock().unwrap();
                    let matches = |request: &Received| request.method == method && request.path.ends_with(suffix);
                    if let Some(index) = received.iter().position(matches) {
                        return received.remove(index);
                    }
                }
                arrived.await;
            }
        };
        match tokio::time::timeout(crate::PATIENCE, find).await {
            Ok(request) => request,
            Err(_) => {
                let seen: Vec<_> =
                    self.state.received.lock().unwrap().iter().map(|r| format!("{} {}", r.method, r.path)).collect();
                panic!("no {method} …{suffix} arrived, only {seen:?}")
            }
        }
    }
}

async fn serve(listener: TcpListener, state: Arc<State>) {
    loop {
        let (stream, _) = listener.accept().await.unwrap();
        let state = state.clone();
        tokio::spawn(async move {
            let service = service_fn(|request| answer(request, state.clone()));
            // An error here is a client that went away or a scripted hang-up.
            let _ = hyper_util::server::conn::auto::Builder::new(TokioExecutor::new())
                .serve_connection(TokioIo::new(stream), service)
                .await;
        });
    }
}

#[derive(Debug)]
struct HungUp;

impl std::error::Error for HungUp {}

impl std::fmt::Display for HungUp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("scripted hang-up")
    }
}

async fn answer(request: Request<Incoming>, state: Arc<State>) -> Result<Response<Full<Bytes>>, HungUp> {
    let (head, body) = request.into_parts();
    let path = head.uri.path().trim_start_matches("/api/v10").to_owned();
    let key = format!("{} {path}", head.method);
    let received = Received {
        method: head.method.to_string(),
        path,
        query: head.uri.query().unwrap_or_default().to_owned(),
        headers: head.headers,
        body: body.collect().await.unwrap().to_bytes(),
    };
    state.received.lock().unwrap().push(received.clone());
    state.arrived.notify_waiters();

    let next = state.next.lock().unwrap().pop_front();
    let queued = next.or_else(|| state.once.lock().unwrap().get_mut(&key).and_then(VecDeque::pop_front));
    let delay = *state.delay.lock().unwrap();
    let respond = state.respond.lock().unwrap().clone();
    let reply = queued
        .or_else(|| respond.and_then(|respond| respond(&received)))
        .or_else(|| state.always.lock().unwrap().get(&key).cloned())
        .unwrap_or_else(|| {
            if key.ends_with("/callback") {
                Reply::status(204)
            } else if key.ends_with("/commands") {
                Reply::json(serde_json::json!([]))
            } else {
                Reply::status(200).body(serde_json::json!({ "id": "1" }))
            }
        });
    tokio::time::sleep(reply.delay + delay).await;
    if reply.hang_up {
        return Err(HungUp);
    }
    let mut response = Response::builder().status(reply.status);
    for (name, value) in reply.headers {
        response = response.header(name, value);
    }
    Ok(response.body(Full::new(reply.body)).unwrap())
}
