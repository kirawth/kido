//! `curl`.

use std::sync::{Arc, LazyLock};
use std::time::Duration;

use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::header::{CONTENT_TYPE, HeaderMap, HeaderValue, LOCATION, USER_AGENT};
use hyper::{Method, Request, StatusCode, Uri};
use hyper_rustls::{HttpsConnector, HttpsConnectorBuilder};
use hyper_util::client::legacy::Client;
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::rt::TokioExecutor;
use kido::Result;
use kido::handler::State;
use serde_json::Value;

use crate::mode::{Mode, ModeContext, Output};
use crate::parse::first_word;
use crate::redact::Cut;
use crate::text::bytes;

const TIMEOUT: Duration = Duration::from_secs(15);
const LIMIT: usize = 2 * 1024 * 1024;
const REDIRECTS: usize = 5;

pub(crate) fn mode<S: State>() -> Mode<S> {
    Mode::new("curl", "Fetch a URL", |ctx| async move {
        tokio::select! {
            output = fetch_mode(&ctx) => output,
            () = ctx.stopped() => Ok(Output::code("Stopped.").failed()),
        }
    })
    .alias("http")
    .alias("fetch")
    .usage("curl [--method=POST] [--json] [--headers] [--head] <url> [body]")
    .example("curl https://discord.com/api/v10/gateway")
    .example("curl --headers example.com")
}

async fn fetch_mode<S: State>(ctx: &ModeContext<S>) -> Result<Output> {
    let (url, body) = first_word(ctx.input());
    if url.is_empty() {
        return Ok(Output::code("Usage: curl [--method=POST] [--json] [--headers] [--head] <url> [body]").failed());
    }
    let url = parse_url(url)?;
    let method = match ctx.flag_value("method") {
        Some(method) => method.to_uppercase().parse().map_err(|_| "there is no such method")?,
        None if ctx.flag("head") => Method::HEAD,
        None if body.is_empty() => Method::GET,
        None => Method::POST,
    };
    let is_json = ctx.flag("json") || body.starts_with(['{', '[']);
    let answer = fetch(method, url, body, is_json, LIMIT).await?;

    let mut text = format!("{} {}\nHTTP {}", answer.method, answer.url, answer.status);
    if ctx.flag("headers") || answer.method == Method::HEAD {
        for (name, value) in &answer.headers {
            text.push_str(&format!("\n{name}: {}", String::from_utf8_lossy(value.as_bytes())));
        }
    }
    let kind = answer.headers.get(CONTENT_TYPE).and_then(|kind| kind.to_str().ok()).unwrap_or_default();
    let (body, language) = readable(kind, &answer.body);
    // The first part of an answer can end in half a secret.
    let body = ctx.console.redactor.redact_cut(&body, Cut { start: false, end: answer.cut });
    if !body.is_empty() {
        text.push_str(&format!("\n\n{body}"));
    }
    if answer.cut {
        text.push_str(&format!("\n\n… cut off after {}", bytes(LIMIT as u64)));
    }
    let output = Output::code(text).language(language).status(bytes(answer.body.len() as u64));
    Ok(if answer.status.is_success() { output } else { output.failed() })
}

/// Downloads a text file, for the form of `/gyo`.
pub(crate) async fn text_file(url: &str, limit: usize) -> Result<String> {
    let answer = fetch(Method::GET, parse_url(url)?, "", false, limit).await?;
    if !answer.status.is_success() {
        return Err(format!("could not download the file: {}", answer.status).into());
    }
    if answer.cut {
        return Err(format!("the file is larger than {}", bytes(limit as u64)).into());
    }
    String::from_utf8(answer.body).map_err(|_| "this is not a text file".into())
}

struct Answer {
    /// Method and address after all redirects.
    method: Method,
    url: Uri,
    status: StatusCode,
    headers: HeaderMap,
    body: Vec<u8>,
    /// Whether there was more than the limit.
    cut: bool,
}

/// The body as text, with a language for its colors.
fn readable(kind: &str, body: &[u8]) -> (String, &'static str) {
    if body.iter().take(8000).any(|&byte| byte == 0) {
        return ("(not text)".to_owned(), "");
    }
    if let Ok(json) = serde_json::from_slice::<Value>(body)
        && (json.is_array() || json.is_object())
    {
        return (format!("{json:#}"), "json");
    }
    let language = ["html", "xml"].into_iter().find(|language| kind.contains(language)).unwrap_or_default();
    (String::from_utf8_lossy(body).into_owned(), language)
}

/// Reads an address. `https` is the default.
fn parse_url(text: &str) -> Result<Uri> {
    let text = if text.contains("://") { text.to_owned() } else { format!("https://{text}") };
    let text = text.split('#').next().unwrap_or_default();
    let url: Uri = text.parse().map_err(|_| "that is not a URL")?;
    match url.scheme_str() {
        Some("http" | "https") if url.host().is_some_and(|host| !host.is_empty()) => Ok(url),
        _ => Err("only http and https URLs can be fetched".into()),
    }
}

/// Where a redirect leads.
fn redirect(from: &Uri, location: &str) -> Result<Uri> {
    let (scheme, host) = (from.scheme_str().unwrap_or("https"), from.authority().map_or("", |host| host.as_str()));
    if location.contains("://") && !location.starts_with('/') {
        parse_url(location)
    } else if location.starts_with("//") {
        parse_url(&format!("{scheme}:{location}"))
    } else if location.starts_with('/') {
        parse_url(&format!("{scheme}://{host}{location}"))
    } else {
        let folder = from.path().rsplit_once('/').map_or("", |(folder, _)| folder);
        parse_url(&format!("{scheme}://{host}{folder}/{location}"))
    }
}

type HttpClient = Client<HttpsConnector<HttpConnector>, Full<Bytes>>;

/// Shared, because reading the certificates takes a while.
fn http_client() -> &'static HttpClient {
    static CLIENT: LazyLock<HttpClient> = LazyLock::new(|| {
        #[allow(
            deprecated,
            reason = "deprecated only for lacking post-quantum keys; the alternative builds four times as long"
        )]
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let tls = rustls::ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .expect("ring supports the default TLS versions")
            .with_root_certificates(webpki_roots::TLS_SERVER_ROOTS.iter().cloned().collect::<rustls::RootCertStore>())
            .with_no_client_auth();
        let connector = HttpsConnectorBuilder::new().with_tls_config(tls).https_or_http().enable_all_versions().build();
        // Without idle connections nothing is left behind when the bot, and with it the runtime, stops.
        Client::builder(TokioExecutor::new()).pool_max_idle_per_host(0).build(connector)
    });
    &CLIENT
}

async fn fetch(method: Method, url: Uri, body: &str, is_json: bool, limit: usize) -> Result<Answer> {
    let request = async {
        let (mut method, mut url, mut body) = (method, url, Bytes::copy_from_slice(body.as_bytes()));
        for _ in 0..=REDIRECTS {
            let mut request = Request::builder().method(&method).uri(&url).header(USER_AGENT, "gyo");
            if is_json && !body.is_empty() {
                request = request.header(CONTENT_TYPE, HeaderValue::from_static("application/json"));
            }
            let response = http_client().request(request.body(Full::new(body.clone()))?).await?;
            let status = response.status();
            let location = response.headers().get(LOCATION).and_then(|location| location.to_str().ok());
            if status.is_redirection()
                && let Some(location) = location
            {
                url = redirect(&url, location)?;
                let repeats = matches!(status, StatusCode::TEMPORARY_REDIRECT | StatusCode::PERMANENT_REDIRECT);
                if !repeats && method != Method::HEAD {
                    (method, body) = (Method::GET, Bytes::new());
                }
                continue;
            }
            let (head, mut stream) = response.into_parts();
            let (mut body, mut cut) = (Vec::new(), false);
            while let Some(frame) = stream.frame().await {
                if let Ok(data) = frame?.into_data() {
                    body.extend_from_slice(&data);
                }
                if body.len() > limit {
                    body.truncate(limit);
                    cut = true;
                    break;
                }
            }
            return Ok(Answer { method, url, status, headers: head.headers, body, cut });
        }
        Err(format!("there were more than {REDIRECTS} redirects").into())
    };
    tokio::time::timeout(TIMEOUT, request).await.map_err(|_| "the server took too long")?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_web_addresses_are_fetched() {
        assert_eq!(parse_url("example.com/a?b=c#d").unwrap(), "https://example.com/a?b=c");
        assert_eq!(parse_url("http://127.0.0.1:80").unwrap(), "http://127.0.0.1:80/");
        for url in ["ftp://example.com", "file:///etc/passwd", "https://", "a b", "http:///x"] {
            assert!(parse_url(url).is_err(), "{url}");
        }
    }

    #[test]
    fn redirects_can_be_relative() {
        let from = parse_url("https://example.com/a/b?c").unwrap();
        for (location, expected) in [
            ("/x", "https://example.com/x"),
            ("x?y", "https://example.com/a/x?y"),
            ("//other.com/x", "https://other.com/x"),
            ("http://other.com/x", "http://other.com/x"),
            ("/x?next=https://a.b", "https://example.com/x?next=https://a.b"),
        ] {
            assert_eq!(redirect(&from, location).unwrap(), expected);
        }
        assert!(redirect(&from, "file:///etc/passwd").is_err());
    }

    #[test]
    fn bodies_are_readable() {
        assert_eq!(readable("", b"{\"a\":1}"), ("{\n  \"a\": 1\n}".into(), "json"));
        assert_eq!(readable("text/html; charset=utf-8", b"<p>"), ("<p>".into(), "html"));
        assert_eq!(readable("image/png", &[1, 0]).0, "(not text)");
    }
}
