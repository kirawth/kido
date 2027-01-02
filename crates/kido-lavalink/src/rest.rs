use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use http_body_util::{BodyExt, Full, Limited};
use hyper::header::{AUTHORIZATION, CONTENT_TYPE, HeaderValue};
use hyper::{Method, Request};
use hyper_rustls::HttpsConnector;
use hyper_util::client::legacy::Client;
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::rt::TokioExecutor;
use kido_core::model::Secret;
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use serde::Deserialize;
use serde_json::Value;
use tokio::time::timeout;

use crate::{LavalinkError, Node};

/// Loading a long playlist takes a while.
const ANSWER: Duration = Duration::from_secs(20);
const LARGEST_ANSWER: usize = 32 * 1024 * 1024;

/// Requests to one server.
pub(crate) struct Rest {
    client: Client<HttpsConnector<HttpConnector>, Full<Bytes>>,
    name: String,
    url: String,
    password: Secret,
}

pub(crate) fn encode(text: &str) -> impl std::fmt::Display {
    utf8_percent_encode(text, NON_ALPHANUMERIC)
}

/// How connections are encrypted.
pub(crate) fn tls() -> rustls::ClientConfig {
    #[allow(
        deprecated,
        reason = "deprecated only for lacking post-quantum keys; the alternative builds four times as long"
    )]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .expect("ring supports the default TLS versions")
        .with_root_certificates(webpki_roots::TLS_SERVER_ROOTS.iter().cloned().collect::<rustls::RootCertStore>())
        .with_no_client_auth()
}

impl Rest {
    pub fn new(node: &Node) -> Self {
        let mut connector = HttpConnector::new();
        connector.enforce_http(false);
        connector.set_nodelay(true);
        let connector = hyper_rustls::HttpsConnectorBuilder::new()
            .with_tls_config(tls())
            .https_or_http()
            .enable_http1()
            .wrap_connector(connector);
        Self {
            client: Client::builder(TokioExecutor::new()).build(connector),
            name: node.name.clone(),
            url: node.url.clone(),
            password: node.password.clone(),
        }
    }

    /// Sends a request. An empty answer is `Null`.
    pub async fn send(&self, method: Method, path: &str, body: Option<Value>) -> Result<Value, LavalinkError> {
        let failed = |reason: String| LavalinkError::Connection { node: self.name.clone(), reason };
        let mut password =
            HeaderValue::from_str(self.password.expose()).map_err(|_| failed("the password cannot be sent".into()))?;
        password.set_sensitive(true);
        let request = Request::builder()
            .method(method)
            .uri(format!("{}{path}", self.url))
            .header(AUTHORIZATION, password)
            .header(CONTENT_TYPE, "application/json")
            .body(Full::from(body.map(|body| body.to_string()).unwrap_or_default()))
            .map_err(|error| failed(error.to_string()))?;
        let work = async {
            let answer = self.client.request(request).await.map_err(|error| failed(error.to_string()))?;
            let status = answer.status();
            let body = Limited::new(answer.into_body(), LARGEST_ANSWER).collect().await;
            Ok((status, body.map_err(|error| failed(error.to_string()))?.to_bytes()))
        };
        let (status, body) =
            timeout(ANSWER, work).await.unwrap_or_else(|_| Err(failed("it does not answer".into())))?;
        if !status.is_success() {
            #[derive(Deserialize)]
            struct Problem {
                message: String,
            }
            let message = serde_json::from_slice(&body)
                .map_or_else(|_| "no reason was given".into(), |Problem { message }| message);
            return Err(LavalinkError::Refused { status: status.as_u16(), message });
        }
        if body.is_empty() {
            return Ok(Value::Null);
        }
        serde_json::from_slice(&body).map_err(|error| failed(error.to_string()))
    }
}
