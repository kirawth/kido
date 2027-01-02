//! Downloads from addresses that users give, without letting them into the network that the bot runs in.

use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::pin::Pin;
use std::task::{Context, Poll, ready};
use std::time::Duration;

use bytes::Bytes;
use http_body_util::Empty;
use hyper::body::{Body as _, Incoming};
use hyper::header::{LOCATION, USER_AGENT};
use hyper::{Request, Uri};
use hyper_util::client::legacy::Client;
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::client::legacy::connect::dns::Name;
use hyper_util::rt::TokioExecutor;
use tokio::io::{AsyncRead, ReadBuf};
use tokio::time::timeout;
use tower_service::Service;

use super::source::SourceError;
use crate::http::tls;

const PATIENCE: Duration = Duration::from_secs(10);
const MOST_REDIRECTS: usize = 5;

/// Whether an address belongs to the internet and not to some network of its own.
pub(super) fn is_public(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(address) => is_public_v4(address),
        IpAddr::V6(address) => is_public_v6(address),
    }
}

fn is_public_v4(address: Ipv4Addr) -> bool {
    let [a, b, c, _] = address.octets();
    !(address.is_private()
        || address.is_loopback()
        || address.is_link_local()
        || address.is_documentation()
        || a == 0
        // Shared by the customers of a provider.
        || a == 100 && (64..128).contains(&b)
        || (a, b, c) == (192, 0, 0)
        || (a, b, c) == (192, 88, 99)
        // For tests of networks.
        || a == 198 && (b == 18 || b == 19)
        // Multicast, reserved and broadcast.
        || a >= 224)
}

fn is_public_v6(address: Ipv6Addr) -> bool {
    let inner = |high: u16, low: u16| {
        let ([a, b], [c, d]) = (high.to_be_bytes(), low.to_be_bytes());
        is_public_v4(Ipv4Addr::new(a, b, c, d))
    };
    match address.segments() {
        // An older address written as a new one, or reached through a translator.
        [0, 0, 0, 0, 0, 0xffff, high, low] | [0x64, 0xff9b, 0, 0, 0, 0, high, low] | [0x2002, high, low, ..] => {
            inner(high, low)
        }
        // Tunnels, documentation and other special uses.
        [0x2001, 0..0x200 | 0xdb8, ..] | [0x3fff, 0..0x1000, ..] => false,
        // Everything else that has been given out.
        [first, ..] => first & 0xe000 == 0x2000,
    }
}

/// Asks for the addresses of a name, and only hands over those that are allowed. The connection goes to what was checked
/// here, so the name cannot change its mind in between.
#[derive(Clone, Copy)]
struct Resolver(fn(IpAddr) -> bool);

impl Service<Name> for Resolver {
    type Response = std::vec::IntoIter<SocketAddr>;
    type Error = io::Error;
    type Future = Pin<Box<dyn Future<Output = io::Result<Self::Response>> + Send>>;

    fn poll_ready(&mut self, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, name: Name) -> Self::Future {
        let Self(is_allowed) = *self;
        Box::pin(async move {
            let found = tokio::net::lookup_host((name.as_str(), 0)).await?;
            let allowed: Vec<_> = found.filter(|address| is_allowed(address.ip())).collect();
            if allowed.is_empty() { Err(io::ErrorKind::PermissionDenied.into()) } else { Ok(allowed.into_iter()) }
        })
    }
}

/// The text of a file, or the sound of a radio station.
pub(super) struct Download {
    body: Incoming,
    rest: Bytes,
}

impl AsyncRead for Download {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, out: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        while self.rest.is_empty() {
            match ready!(Pin::new(&mut self.body).poll_frame(cx)) {
                None => return Poll::Ready(Ok(())),
                Some(Ok(frame)) => self.rest = frame.into_data().unwrap_or_default(),
                Some(Err(error)) => return Poll::Ready(Err(io::Error::other(error))),
            }
        }
        let length = self.rest.len().min(out.remaining());
        out.put_slice(&self.rest.split_to(length));
        Poll::Ready(Ok(()))
    }
}

pub(super) async fn download(url: &str, is_allowed: fn(IpAddr) -> bool) -> Result<Download, SourceError> {
    let invalid = |_| SourceError::Invalid("this is no address");
    let mut connector = HttpConnector::new_with_resolver(Resolver(is_allowed));
    connector.enforce_http(false);
    connector.set_connect_timeout(Some(PATIENCE));
    let connector = hyper_rustls::HttpsConnectorBuilder::new()
        .with_tls_config(tls())
        .https_or_http()
        .enable_all_versions()
        .wrap_connector(connector);
    let client = Client::builder(TokioExecutor::new()).build::<_, Empty<Bytes>>(connector);
    let mut uri: Uri = url.parse().map_err(invalid)?;
    for _ in 0..=MOST_REDIRECTS {
        check(&uri, is_allowed)?;
        let request = Request::get(uri.clone()).header(USER_AGENT, "kido").body(Empty::new());
        let request = request.map_err(|_| SourceError::Invalid("this is no address"))?;
        let answer = match timeout(PATIENCE, client.request(request)).await {
            Ok(Ok(answer)) => answer,
            Ok(Err(error)) if was_refused(&error) => return Err(SourceError::Private),
            Ok(Err(error)) => return Err(io::Error::other(error).into()),
            Err(_) => return Err(io::Error::from(io::ErrorKind::TimedOut).into()),
        };
        let status = answer.status();
        if status.is_success() {
            return Ok(Download { body: answer.into_body(), rest: Bytes::new() });
        }
        let next = answer.headers().get(LOCATION).filter(|_| status.is_redirection());
        let Some(next) = next.and_then(|next| next.to_str().ok()) else {
            return Err(io::Error::other(format!("the server answered with {status}")).into());
        };
        uri = follow(&uri, next).ok_or(SourceError::Invalid("the server sent an address that makes no sense"))?;
    }
    Err(SourceError::Invalid("the server sends from one address to the next"))
}

/// Addresses made of numbers never reach the resolver.
fn check(uri: &Uri, is_allowed: fn(IpAddr) -> bool) -> Result<(), SourceError> {
    if !matches!(uri.scheme_str(), Some("http" | "https")) {
        return Err(SourceError::Invalid("the address does not begin with http:// or https://"));
    }
    let host = uri.host().unwrap_or_default();
    match host.trim_start_matches('[').trim_end_matches(']').parse() {
        Ok(address) if !is_allowed(address) => Err(SourceError::Private),
        _ => Ok(()),
    }
}

/// Whether it was the resolver that said no.
fn was_refused(error: &(dyn std::error::Error + 'static)) -> bool {
    let mut next = Some(error);
    while let Some(error) = next {
        if error.downcast_ref::<io::Error>().is_some_and(|error| error.kind() == io::ErrorKind::PermissionDenied) {
            return true;
        }
        next = error.source();
    }
    false
}

/// Where a redirect leads, which may leave out what stays the same.
fn follow(from: &Uri, to: &str) -> Option<Uri> {
    let (scheme, authority) = (from.scheme_str()?, from.authority()?);
    let text = if to.contains("://") {
        to.to_owned()
    } else if let Some(rest) = to.strip_prefix("//") {
        format!("{scheme}://{rest}")
    } else if to.starts_with('/') {
        format!("{scheme}://{authority}{to}")
    } else {
        let folder = from.path().rsplit_once('/').map_or("", |(folder, _)| folder);
        format!("{scheme}://{authority}{folder}/{to}")
    };
    text.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[test]
    fn knows_which_addresses_are_public() {
        let check = |text: &str| is_public(text.parse().unwrap());
        for public in
            ["1.1.1.1", "8.8.8.8", "172.32.0.1", "100.128.0.1", "2606:4700::1111", "::ffff:1.1.1.1", "2002:101:101::"]
        {
            assert!(check(public), "{public}");
        }
        for private in [
            "127.0.0.1",
            "10.1.2.3",
            "172.16.0.1",
            "192.168.1.1",
            "169.254.169.254",
            "0.0.0.0",
            "100.64.0.1",
            "224.0.0.1",
            "255.255.255.255",
            "198.18.0.1",
            "192.0.0.8",
            "::",
            "::1",
            "fe80::1",
            "fc00::1",
            "fd00:ec2::254",
            "ff02::1",
            "::ffff:127.0.0.1",
            "::ffff:a9fe:a9fe",
            "64:ff9b::a00:1",
            "2002:7f00:1::",
            "2001:db8::1",
            "2001::1",
            "::7f00:1",
        ] {
            assert!(!check(private), "{private}");
        }
    }

    #[test]
    fn follows_redirects() {
        let from = "https://a.example/one/two?x=1".parse().unwrap();
        let to = |to| follow(&from, to).unwrap().to_string();
        assert_eq!(to("http://b.example/"), "http://b.example/");
        assert_eq!(to("//b.example/c"), "https://b.example/c");
        assert_eq!(to("/c"), "https://a.example/c");
        assert_eq!(to("c?d"), "https://a.example/one/c?d");
    }

    /// Answers one request after the other with these texts.
    async fn server(answers: Vec<String>) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move {
            for answer in answers {
                let (mut stream, _) = listener.accept().await.unwrap();
                let _ = stream.read(&mut [0; 1024]).await;
                stream.write_all(answer.as_bytes()).await.unwrap();
            }
        });
        address.to_string()
    }

    fn redirect(to: &str) -> String {
        format!("HTTP/1.1 302 Found\r\nlocation: {to}\r\ncontent-length: 0\r\nconnection: close\r\n\r\n")
    }

    #[tokio::test]
    async fn downloads_but_not_from_private_networks() {
        let sound = "HTTP/1.1 200 OK\r\ncontent-length: 5\r\nconnection: close\r\n\r\nsound";
        let address = server(vec![redirect("/there"), sound.into()]).await;
        let mut text = String::new();
        let mut download = super::download(&format!("http://{address}/here"), |_| true).await.unwrap();
        download.read_to_string(&mut text).await.unwrap();
        assert_eq!(text, "sound");

        let blocked = async |url: &str| matches!(super::download(url, is_public).await, Err(SourceError::Private));
        assert!(blocked(&format!("http://{address}/")).await);
        assert!(blocked("http://[::1]/").await);
        // The name of this machine, which only the resolver finds out.
        assert!(blocked(&format!("http://localhost:{}/", address.rsplit_once(':').unwrap().1)).await);

        // A server that is allowed sends to one that is not.
        let port = server(vec![redirect("http://169.254.169.254/latest/meta-data/")]).await;
        let only_here = |address: IpAddr| address.is_loopback();
        assert!(matches!(super::download(&format!("http://{port}/"), only_here).await, Err(SourceError::Private)));
        assert!(matches!(super::download("file:///etc/passwd", |_| true).await, Err(SourceError::Invalid(_))));
    }
}
