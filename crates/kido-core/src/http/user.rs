use std::fmt;

use super::{Http, Raw};

/// A REST client that acts for a user, made by [`Http::user`]. Clones share rate limits.
///
/// It has the operations a user token can call, and no others:
///
/// ```no_run
/// # async fn example(http: kido_core::http::Http, token: kido_core::model::Secret) -> Result<(), kido_core::http::HttpError> {
/// let user = http.user(&token);
/// let guilds = user.list_my_guilds().await?;
/// # Ok(())
/// # }
/// ```
///
/// ```compile_fail,E0599
/// # async fn example(http: kido_core::http::Http, token: kido_core::model::Secret) -> Result<(), kido_core::http::HttpError> {
/// // Only a bot can do this.
/// http.user(&token).create_message(1.into(), "Hello").await?;
/// # Ok(())
/// # }
/// ```
///
/// [`HttpError::InvalidToken`](super::HttpError::InvalidToken) means that the token has expired or
/// was revoked.
#[derive(Clone)]
pub struct UserHttp(pub(super) Http);

impl fmt::Debug for UserHttp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("UserHttp").finish_non_exhaustive()
    }
}

impl UserHttp {
    /// Requests to any route with the user's token.
    pub fn raw(&self) -> Raw<'_> {
        self.0.raw()
    }
}
