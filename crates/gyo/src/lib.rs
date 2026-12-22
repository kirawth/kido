#![doc = include_str!("../README.md")]
#![forbid(unsafe_code)]

mod audit;
mod builder;
mod console;
mod explore;
mod handlers;
mod mode;
mod modes;
mod parse;
mod redact;
mod session;
#[cfg(feature = "shell")]
mod stream;
mod text;
mod view;

use std::pin::Pin;

pub use audit::{AuditEntry, Outcome};
pub use builder::{Gyo, GyoBuilder};
pub use mode::{Live, Mode, ModeContext, Output, RedisAdapter, SqlAdapter};
#[cfg(feature = "eval")]
pub use rhai;

type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;
