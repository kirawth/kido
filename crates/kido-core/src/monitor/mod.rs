//! See what a running bot does: [`Monitor`] has pages for health checks, numbers for Prometheus and a page to look at,
//! and [`ErrorReports`] sends errors to a Discord channel or to Sentry.
//!
//! Every line that Kido or a handler logs belongs to a span of [`tracing`] with the details:
//!
//! - `handler` for a command, component or modal, with its `name`, `user`, `guild` and `shard`.
//! - `event` for an event handler, with its `name` and `shard`.
//! - `task` for what [`Client::spawn`](crate::client::Client::spawn) runs, with its `name`.
//! - `part` for what [`timed`] measures, with its `name`.
//! - `request` for a request to Discord, with its `method`, `route` and `status`. Its level is DEBUG.

mod code;
mod metrics;
mod parts;
mod report;
mod server;

pub use code::ErrorCode;
pub use parts::timed;
pub(crate) use parts::{began, limited, measure, requested, waited_for_users};
pub use report::ErrorReports;
pub use server::Monitor;

/// An error with everything that caused it, on one line.
pub(crate) fn with_causes(error: &crate::Error) -> String {
    let mut text = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        text.push_str(&format!(": {cause}"));
        source = cause.source();
    }
    text
}
