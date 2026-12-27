//! The built-in modes.

pub(crate) mod data;
#[cfg(feature = "eval")]
pub(crate) mod eval;
pub(crate) mod files;
pub(crate) mod net;
#[cfg(feature = "shell")]
pub(crate) mod shell;
pub(crate) mod system;
#[cfg(feature = "voice")]
pub(crate) mod voice;
pub(crate) mod watch;
