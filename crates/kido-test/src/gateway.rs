use std::io::Write;
use std::time::Duration;

use flate2::Compression;
use flate2::write::ZlibEncoder;
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Mutex, mpsc};
use tokio::task::JoinHandle;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::handshake::server::{Request, Response};
use tokio_tungstenite::tungstenite::protocol::CloseFrame;

use crate::{APPLICATION_ID, PATIENCE};

/// The gateway server.
pub struct Gateway {
    url: String,
    connections: Mutex<mpsc::UnboundedReceiver<Connection>>,
    server: JoinHandle<()>,
}

impl Drop for Gateway {
    fn drop(&mut self) {
        self.server.abort();
    }
}

impl Gateway {
    pub(crate) async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}", listener.local_addr().unwrap());
        let (sender, connections) = mpsc::unbounded_channel();
        let server = tokio::spawn(serve(listener, sender));
        Self { url, connections: Mutex::new(connections), server }
    }

    /// Address of the server.
    pub fn url(&self) -> &str {
        &self.url
    }

    /// The next connection a client opens.
    pub async fn accept(&self) -> Connection {
        let mut connections = self.connections.lock().await;
        tokio::time::timeout(PATIENCE, connections.recv()).await.expect("no client connected").unwrap()
    }

    pub(crate) async fn next_connection(&self) -> Option<Connection> {
        self.connections.lock().await.recv().await
    }

    /// Accepts a connection and brings it to the point where events can be sent.
    pub async fn accept_ready(&self) -> Connection {
        let mut connection = self.accept().await;
        connection.hello(Duration::from_secs(41)).await;
        let identify = connection.expect(2).await;
        connection.ready("session", self.url(), &identify["d"]["shard"]).await;
        connection
    }

    /// Whether nobody connects for a while.
    pub async fn stays_quiet(&self, time: Duration) -> bool {
        tokio::time::timeout(time, self.connections.lock().await.recv()).await.is_err()
    }
}

async fn serve(listener: TcpListener, connections: mpsc::UnboundedSender<Connection>) {
    loop {
        let (stream, _) = listener.accept().await.unwrap();
        let mut query = String::new();
        #[allow(clippy::result_large_err, reason = "the signature is given by the WebSocket library")]
        let remember_query = |request: &Request, response: Response| {
            query = request.uri().query().unwrap_or_default().to_owned();
            Ok(response)
        };
        let Ok(socket) = tokio_tungstenite::accept_hdr_async(stream, remember_query).await else { continue };
        let encoder = query.contains("compress=zlib-stream").then(|| ZlibEncoder::new(Vec::new(), Compression::fast()));
        if connections.send(Connection { socket, query, encoder, sequence: 0 }).is_err() {
            return;
        }
    }
}

/// One client on the gateway.
pub struct Connection {
    socket: WebSocketStream<TcpStream>,
    /// The query the client connected with.
    pub query: String,
    encoder: Option<ZlibEncoder<Vec<u8>>>,
    /// Sequence number of the last event sent.
    pub sequence: u64,
}

/// The events of a recording.
pub(crate) fn recorded(recording: &str) -> impl Iterator<Item = (String, Value)> + '_ {
    recording.lines().filter(|line| !line.trim().is_empty()).map(|line| {
        let mut event: Value = serde_json::from_str(line).expect("each line of a recording is JSON");
        (event["t"].as_str().expect("each event has a name").to_owned(), event["d"].take())
    })
}

impl Connection {
    /// Sends raw text as Discord would.
    pub async fn send_text(&mut self, text: &str) {
        let message = match &mut self.encoder {
            None => Message::text(text),
            Some(encoder) => {
                encoder.write_all(text.as_bytes()).unwrap();
                encoder.flush().unwrap();
                Message::binary(std::mem::take(encoder.get_mut()))
            }
        };
        // The client may already be gone, which the test notices on its side.
        let _ = self.socket.send(message).await;
    }

    /// Sends a payload.
    pub async fn send(&mut self, payload: Value) {
        self.send_text(&payload.to_string()).await;
    }

    /// Sends hello with a heartbeat interval.
    pub async fn hello(&mut self, interval: Duration) {
        self.send(
            json!({ "op": 10, "d": { "heartbeat_interval": interval.as_millis() as u64 }, "s": null, "t": null }),
        )
        .await;
    }

    /// Sends an event with the next sequence number.
    pub async fn dispatch(&mut self, name: &str, data: Value) {
        self.sequence += 1;
        self.send(json!({ "op": 0, "t": name, "s": self.sequence, "d": data })).await;
    }

    /// Sends every event of a recording from `kido::record`.
    pub async fn play(&mut self, recording: &str) {
        for (name, data) in recorded(recording) {
            self.dispatch(&name, data).await;
        }
    }

    /// Starts a session.
    pub async fn ready(&mut self, session: &str, resume_url: &str, shard: &Value) {
        self.ready_with(session, resume_url, shard, &[]).await;
    }

    /// The same for a bot that is in some guilds, which have to follow.
    pub(crate) async fn ready_with(&mut self, session: &str, resume_url: &str, shard: &Value, guilds: &[Value]) {
        let guilds: Vec<_> = guilds.iter().map(|id| json!({ "id": id, "unavailable": true })).collect();
        let data = json!({
            "v": 10,
            "user": { "id": APPLICATION_ID.to_string(), "username": "kido", "discriminator": "0", "bot": true },
            "guilds": guilds,
            "session_id": session,
            "resume_gateway_url": resume_url,
            "shard": shard,
            "application": { "id": APPLICATION_ID.to_string(), "flags": 0 },
        });
        self.dispatch("READY", data).await;
    }

    /// The next payload from the client, or the close code it left with. Heartbeats are answered.
    pub async fn next(&mut self) -> Result<Value, Option<u16>> {
        loop {
            let payload = self.next_raw().await?;
            if payload["op"] != 1 {
                return Ok(payload);
            }
            self.send(json!({ "op": 11 })).await;
        }
    }

    /// Like [`Connection::next`], but shows heartbeats and does not answer them.
    pub async fn next_raw(&mut self) -> Result<Value, Option<u16>> {
        loop {
            let message = tokio::time::timeout(PATIENCE, self.socket.next()).await.expect("the client sent nothing");
            match message {
                Some(Ok(Message::Text(text))) => return Ok(serde_json::from_str(&text).unwrap()),
                Some(Ok(Message::Close(frame))) => return Err(frame.map(|frame| frame.code.into())),
                Some(Ok(_)) => {}
                None | Some(Err(_)) => return Err(None),
            }
        }
    }

    /// The next payload, which must have this opcode.
    pub async fn expect(&mut self, opcode: u8) -> Value {
        let payload = self
            .next()
            .await
            .unwrap_or_else(|code| panic!("the client left with {code:?} instead of sending {opcode}"));
        assert_eq!(payload["op"], opcode, "{payload}");
        payload
    }

    /// Closes the connection with a code.
    pub async fn close(mut self, code: u16) {
        let _ = self.socket.close(Some(CloseFrame { code: code.into(), reason: "".into() })).await;
        // Wait for the client's side of the handshake so the code is not lost.
        while let Ok(Some(Ok(_))) = tokio::time::timeout(PATIENCE, self.socket.next()).await {}
    }
}
