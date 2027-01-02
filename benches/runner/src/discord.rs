//! A stand-in for Discord that is as fast as possible, because everything is encoded beforehand.

use std::convert::Infallible;
use std::io::Write;
use std::time::{Duration, Instant};

use bytes::Bytes;
use futures_util::StreamExt;
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::service::service_fn;
use hyper::{Method, Request, Response};
use hyper_util::rt::TokioIo;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;

use crate::data;

/// How a library asks for compression.
#[derive(Clone, Copy, Debug)]
pub enum Compression {
    /// `compress=zlib-stream`, one zlib context for the connection.
    ZlibStream,
    /// `compress=zstd-stream`, one zstd context for the connection.
    ZstdStream,
    /// `compress` in identify. Discord then compresses payloads that are large, each on its own.
    Payload,
    None,
}

enum Encoder {
    Zlib(flate2::write::ZlibEncoder<Vec<u8>>),
    Zstd(zstd::stream::write::Encoder<'static, Vec<u8>>),
    Payload,
    None,
}

/// Turns payloads into WebSocket frames.
pub struct Frames {
    encoder: Encoder,
    sequence: u64,
}

impl Frames {
    pub fn new(compression: Compression) -> Self {
        let encoder = match compression {
            Compression::ZlibStream => {
                Encoder::Zlib(flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default()))
            }
            Compression::ZstdStream => Encoder::Zstd(zstd::stream::write::Encoder::new(Vec::new(), 0).unwrap()),
            Compression::Payload => Encoder::Payload,
            Compression::None => Encoder::None,
        };
        Self { encoder, sequence: 0 }
    }

    pub fn payload(&mut self, payload: &Value, out: &mut Vec<u8>) {
        let text = payload.to_string();
        match &mut self.encoder {
            Encoder::Zlib(encoder) => {
                encoder.write_all(text.as_bytes()).unwrap();
                encoder.flush().unwrap();
                frame(2, encoder.get_ref(), out);
                encoder.get_mut().clear();
            }
            Encoder::Zstd(encoder) => {
                encoder.write_all(text.as_bytes()).unwrap();
                encoder.flush().unwrap();
                frame(2, encoder.get_ref(), out);
                encoder.get_mut().clear();
            }
            Encoder::Payload if text.len() > 4096 => {
                let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
                encoder.write_all(text.as_bytes()).unwrap();
                frame(2, &encoder.finish().unwrap(), out);
            }
            Encoder::Payload | Encoder::None => frame(1, text.as_bytes(), out),
        }
    }

    pub fn event(&mut self, kind: &str, data: &Value, out: &mut Vec<u8>) {
        self.sequence += 1;
        self.payload(&json!({ "t": kind, "s": self.sequence, "op": 0, "d": data }), out);
    }
}

/// One unmasked frame, as servers send them.
fn frame(opcode: u8, payload: &[u8], out: &mut Vec<u8>) {
    out.push(0x80 | opcode);
    match payload.len() {
        length @ 0..=125 => out.push(length as u8),
        length @ 126..=0xFFFF => {
            out.push(126);
            out.extend_from_slice(&(length as u16).to_be_bytes());
        }
        length => {
            out.push(127);
            out.extend_from_slice(&(length as u64).to_be_bytes());
        }
    }
    out.extend_from_slice(payload);
}

pub struct Discord {
    pub api: String,
    pub gateway: String,
    listener: TcpListener,
    /// When each answer to an interaction arrived.
    pub answers: mpsc::UnboundedReceiver<Instant>,
}

impl Discord {
    pub async fn start() -> Self {
        let rest = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let api = format!("http://{}", rest.local_addr().unwrap());
        let gateway = format!("ws://{}", listener.local_addr().unwrap());
        let (sender, answers) = mpsc::unbounded_channel();
        tokio::spawn(serve(rest, gateway.clone(), sender));
        Self { api, gateway, listener, answers }
    }

    /// Accepts the bot and starts a session.
    pub async fn connect(&self, frames: &mut Frames) -> TcpStream {
        let (stream, _) = self.listener.accept().await.unwrap();
        stream.set_nodelay(true).unwrap();
        let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
        let mut out = Vec::new();
        frames.payload(
            &json!({ "t": null, "s": null, "op": 10, "d": { "heartbeat_interval": 600_000, "_trace": [] } }),
            &mut out,
        );
        // Seyfert loses what comes together with the answer to its handshake.
        tokio::time::sleep(Duration::from_millis(50)).await;
        socket.get_mut().write_all(&out).await.unwrap();
        while let Some(message) = socket.next().await {
            let message = message.unwrap();
            // Seyfert sends a ping of WebSocket first.
            if !message.is_text() {
                continue;
            }
            let message: Value = serde_json::from_str(message.to_text().unwrap()).unwrap();
            if message["op"] == 2 {
                break;
            }
        }
        let mut stream = socket.into_inner();
        out.clear();
        frames.event("READY", &data::ready(&self.gateway), &mut out);
        stream.write_all(&out).await.unwrap();
        stream
    }
}

/// Reads what the bot sends, so that its side never blocks. Nothing answers heartbeats, so the interval above is
/// longer than any measurement: a bot leaves a connection that does not answer them.
pub async fn send(stream: TcpStream, mut bytes: mpsc::Receiver<Vec<u8>>) {
    let (mut read, mut write) = stream.into_split();
    let ignore = async {
        let mut buffer = [0; 1024];
        while read.read(&mut buffer).await.is_ok_and(|length| length > 0) {}
    };
    let write = async {
        while let Some(bytes) = bytes.recv().await {
            if write.write_all(&bytes).await.is_err() {
                return;
            }
        }
    };
    tokio::join!(ignore, write);
}

async fn serve(listener: TcpListener, gateway: String, answers: mpsc::UnboundedSender<Instant>) {
    loop {
        let (stream, _) = listener.accept().await.unwrap();
        stream.set_nodelay(true).unwrap();
        let (gateway, answers) = (gateway.clone(), answers.clone());
        tokio::spawn(async move {
            let service = service_fn(|request| answer(request, &gateway, &answers));
            let _ = hyper::server::conn::http1::Builder::new().serve_connection(TokioIo::new(stream), service).await;
        });
    }
}

async fn answer(
    request: Request<Incoming>,
    gateway: &str,
    answers: &mpsc::UnboundedSender<Instant>,
) -> Result<Response<Full<Bytes>>, Infallible> {
    let (method, path) = (request.method().clone(), request.uri().path().to_owned());
    let body = request.into_body().collect().await.map(|body| body.to_bytes()).unwrap_or_default();
    let limit = json!({ "total": 1000, "remaining": 1000, "reset_after": 0, "max_concurrency": 1 });
    let value = match path.trim_start_matches("/api/v10") {
        "/gateway/bot" => json!({ "url": gateway, "shards": 1, "session_start_limit": limit }),
        "/gateway" => json!({ "url": gateway }),
        "/users/@me" => data::me(),
        "/applications/@me" | "/oauth2/applications/@me" => data::application(),
        path if path.ends_with("/commands") && method == Method::GET => json!([]),
        path if path.ends_with("/commands") => {
            let mut commands: Value = serde_json::from_slice(&body).unwrap();
            for command in commands.as_array_mut().unwrap() {
                if command["type"].is_null() {
                    command["type"] = 1.into();
                }
                command["id"] = "1300000000000000001".into();
                command["version"] = "1300000000000000002".into();
                command["application_id"] = data::APPLICATION_ID.to_string().into();
            }
            commands
        }
        path if path.ends_with("/callback") => {
            let _ = answers.send(Instant::now());
            return Ok(Response::builder().status(204).body(Full::default()).unwrap());
        }
        path => panic!("no answer for {method} {path}"),
    };
    let response = Response::builder().header("content-type", "application/json");
    Ok(response.body(value.to_string().into()).unwrap())
}
