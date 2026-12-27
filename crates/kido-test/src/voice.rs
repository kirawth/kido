use std::net::SocketAddr;

use futures_util::{SinkExt, StreamExt};
use ring::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use serde_json::{Value, json};
use tokio::net::{TcpListener, TcpStream, UdpSocket};
use tokio::time::timeout;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::protocol::CloseFrame;

use crate::PATIENCE;

const KEY: [u8; 32] = [9; 32];
const MODE: &str = "aead_aes256_gcm_rtpsize";
const SSRC: u32 = 1_000;

/// A voice server, with its gateway and its UDP side.
pub struct VoiceServer {
    listener: TcpListener,
    udp: UdpSocket,
}

/// A client on the voice gateway.
pub struct VoiceConnection(WebSocketStream<TcpStream>);

/// A packet of sound that arrived.
#[derive(Debug)]
pub struct Sound {
    /// Where it came from.
    pub from: SocketAddr,
    /// Number of the packet.
    pub sequence: u16,
    /// Its time in samples.
    pub timestamp: u32,
    /// The Opus packet.
    pub opus: Vec<u8>,
}

fn key() -> LessSafeKey {
    LessSafeKey::new(UnboundKey::new(&AES_256_GCM, &KEY).unwrap())
}

fn nonce(counter: &[u8]) -> Nonce {
    let mut nonce = [0; 12];
    nonce[..4].copy_from_slice(counter);
    Nonce::assume_unique_for_key(nonce)
}

impl VoiceServer {
    /// Starts a server on free ports.
    pub async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        Self { listener, udp: UdpSocket::bind("127.0.0.1:0").await.unwrap() }
    }

    /// The endpoint to announce in `VOICE_SERVER_UPDATE`.
    pub fn endpoint(&self) -> String {
        format!("ws://{}", self.listener.local_addr().unwrap())
    }

    /// The next connection that a client opens, after saying hello.
    pub async fn accept(&self) -> VoiceConnection {
        let (stream, _) = timeout(PATIENCE, self.listener.accept()).await.expect("no client connected").unwrap();
        let mut connection = VoiceConnection(tokio_tungstenite::accept_async(stream).await.unwrap());
        connection.send(json!({ "op": 8, "d": { "v": 8, "heartbeat_interval": 13_750.0 } })).await;
        connection
    }

    /// Accepts a connection and brings it to the point where sound can flow, without end-to-end encryption.
    /// Returns the client's identify too.
    pub async fn accept_ready(&self) -> (VoiceConnection, Value) {
        let mut connection = self.accept().await;
        let identify = connection.expect(0).await;
        let port = self.udp.local_addr().unwrap().port();
        let modes = [MODE, "aead_xchacha20_poly1305_rtpsize"];
        let ready = json!({ "ssrc": SSRC, "ip": "127.0.0.1", "port": port, "modes": modes });
        connection.send(json!({ "op": 2, "d": ready })).await;
        let address = self.answer_discovery().await;
        let choice = connection.expect(1).await;
        let expected = json!({ "address": address.ip(), "port": address.port(), "mode": MODE });
        assert_eq!(choice["d"], json!({ "protocol": "udp", "data": expected }));
        let session = json!({ "mode": MODE, "secret_key": KEY, "dave_protocol_version": 0 });
        connection.send(json!({ "op": 4, "d": session })).await;
        (connection, identify["d"].clone())
    }

    async fn answer_discovery(&self) -> SocketAddr {
        let mut request = [0; 74];
        let from = loop {
            let received = timeout(PATIENCE, self.udp.recv_from(&mut request)).await.expect("no packet came");
            let (length, from) = received.unwrap();
            // An earlier session may still keep its connection open.
            if length == request.len() {
                assert_eq!(request[..4], [0, 1, 0, 70]);
                break from;
            }
        };
        // Like Discord, it stays silent until something else follows.
        while timeout(PATIENCE, self.udp.recv_from(&mut request)).await.expect("nothing followed").unwrap().0 != 8 {}
        let mut answer = [0; 74];
        answer[..8].copy_from_slice(&[&[0, 2, 0, 70], &SSRC.to_be_bytes()[..]].concat());
        let address = from.ip().to_string();
        answer[8..8 + address.len()].copy_from_slice(address.as_bytes());
        answer[72..].copy_from_slice(&from.port().to_be_bytes());
        self.udp.send_to(&answer, from).await.unwrap();
        from
    }

    /// The next packet of sound. Those that keep the connection open are skipped.
    pub async fn sound(&self) -> Sound {
        let mut packet = [0; 2_000];
        loop {
            let received = timeout(PATIENCE, self.udp.recv_from(&mut packet)).await.expect("no sound came");
            let (length, from) = received.unwrap();
            if length < 32 {
                continue;
            }
            let (head, rest) = packet[..length].split_at_mut(12);
            assert_eq!((head[0], head[1] & 0x7f, &head[8..]), (0x80, 0x78, &SSRC.to_be_bytes()[..]));
            let (data, counter) = rest.split_at_mut(length - 16);
            let opus = key().open_in_place(nonce(counter), Aad::from(&*head), data).expect("wrong encryption").to_vec();
            let (sequence, timestamp) = (head[2..4].try_into().unwrap(), head[4..8].try_into().unwrap());
            return Sound {
                from,
                sequence: u16::from_be_bytes(sequence),
                timestamp: u32::from_be_bytes(timestamp),
                opus,
            };
        }
    }

    /// Whether no sound comes for a while.
    pub async fn stays_silent(&self, time: std::time::Duration) -> bool {
        timeout(time, self.sound()).await.is_err()
    }

    /// Sends a packet of sound as if from somebody else in the call.
    pub async fn send_sound(&self, to: SocketAddr, ssrc: u32, sequence: u16, timestamp: u32, opus: &[u8]) {
        let head = [&[0x80, 0x78], &sequence.to_be_bytes()[..], &timestamp.to_be_bytes()[..], &ssrc.to_be_bytes()[..]]
            .concat();
        let counter = [ssrc as u8, 0, (sequence >> 8) as u8, sequence as u8];
        let mut data = opus.to_vec();
        key().seal_in_place_append_tag(nonce(&counter), Aad::from(&head), &mut data).unwrap();
        self.udp.send_to(&[head, data, counter.to_vec()].concat(), to).await.unwrap();
    }
}

impl VoiceConnection {
    /// Sends a message.
    pub async fn send(&mut self, message: Value) {
        // The client may already be gone, which the test notices on its side.
        let _ = self.0.send(Message::text(message.to_string())).await;
    }

    /// The next message from the client, or the close code it left with. Heartbeats are answered.
    pub async fn next(&mut self) -> Result<Value, Option<u16>> {
        loop {
            let message = timeout(PATIENCE, self.0.next()).await.expect("the client sent nothing");
            let message: Value = match message {
                Some(Ok(Message::Text(text))) => serde_json::from_str(&text).unwrap(),
                Some(Ok(Message::Close(frame))) => return Err(frame.map(|frame| frame.code.into())),
                Some(Ok(_)) => continue,
                None | Some(Err(_)) => return Err(None),
            };
            if message["op"] != 3 {
                return Ok(message);
            }
            self.send(json!({ "op": 6, "d": { "t": message["d"]["t"] } })).await;
        }
    }

    /// The next message with this opcode. Others are skipped.
    pub async fn expect(&mut self, opcode: u8) -> Value {
        loop {
            let message = self.next().await;
            let message =
                message.unwrap_or_else(|code| panic!("the client left with {code:?} instead of sending {opcode}"));
            if message["op"] == opcode {
                return message;
            }
        }
    }

    /// Closes the connection with a code.
    pub async fn close(mut self, code: u16) {
        let _ = self.0.close(Some(CloseFrame { code: code.into(), reason: "".into() })).await;
        while let Ok(Some(Ok(_))) = timeout(PATIENCE, self.0.next()).await {}
    }
}
