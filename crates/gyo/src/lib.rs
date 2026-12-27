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
mod remote;
mod session;
#[cfg(feature = "config")]
mod settings;
#[cfg(feature = "shell")]
mod stream;
mod text;
mod view;

use std::pin::Pin;
use std::sync::{Mutex, MutexGuard, PoisonError};

pub use audit::{AuditEntry, Outcome};
pub use builder::{Gyo, GyoBuilder};
pub use mode::{Live, Mode, ModeContext, Output, RedisAdapter, SqlAdapter};
#[cfg(feature = "eval")]
pub use rhai;

type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Locks, also after a panic. Nothing that can panic halfway through a change runs while a lock is held.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
