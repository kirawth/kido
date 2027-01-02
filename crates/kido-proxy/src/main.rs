//! `kido-proxy 127.0.0.1:8080` sends requests on to Discord, as fast as its limits allow.

use std::process::ExitCode;

use kido_proxy::Proxy;
use tokio::net::TcpListener;

const HELP: &str = "\
Sends requests on to Discord, as fast as its rate limits allow.

Usage: kido-proxy [address]

The address is 127.0.0.1:8080 if there is none, or what KIDO_PROXY_ADDRESS says. Programs then use
http://127.0.0.1:8080/api/v10 instead of https://discord.com/api/v10, with their own token.";

#[tokio::main]
async fn main() -> ExitCode {
    let address = std::env::args().nth(1).or_else(|| std::env::var("KIDO_PROXY_ADDRESS").ok());
    let address = address.unwrap_or_else(|| "127.0.0.1:8080".to_owned());
    if matches!(&*address, "-h" | "--help" | "help") {
        println!("{HELP}");
        return ExitCode::SUCCESS;
    }
    let listener = match TcpListener::bind(&address).await {
        Ok(listener) => listener,
        Err(error) => {
            eprintln!("cannot listen on `{address}`: {error}");
            return ExitCode::FAILURE;
        }
    };
    println!("listening on http://{address}/api/v10");
    let proxy = Proxy::new();
    tokio::select! {
        result = proxy.serve(listener) => {
            if let Err(error) = result {
                eprintln!("{error}");
                return ExitCode::FAILURE;
            }
        }
        () = stopped() => {}
    }
    ExitCode::SUCCESS
}

/// Ctrl + C, or what Docker and systemd send.
async fn stopped() {
    #[cfg(unix)]
    if let Ok(mut terminate) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = terminate.recv() => {}
        }
        return;
    }
    let _ = tokio::signal::ctrl_c().await;
}
