//! Reusable parts of bots.

use crate::client::ClientBuilder;
use crate::handler::State;

/// A reusable part of a bot.
///
/// A plugin can do whatever a bot can: add commands, components, modals and event handlers, observe raw
/// events, REST requests and middleware, and run code on start and stop.
///
/// ```
/// use kido_core::client::ClientBuilder;
/// use kido_core::handler::State;
/// use kido_core::plugin::Plugin;
///
/// struct LogRequests;
///
/// impl<S: State> Plugin<S> for LogRequests {
///     fn install(self, bot: ClientBuilder<S>) -> ClientBuilder<S> {
///         bot.observe_requests(|request| println!("{} {} {:?}", request.method, request.route, request.status))
///     }
/// }
/// ```
pub trait Plugin<S: State> {
    /// Adds the plugin to a bot.
    fn install(self, bot: ClientBuilder<S>) -> ClientBuilder<S>;
}
