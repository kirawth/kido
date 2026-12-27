//! Lets users log in with Discord and act through your application.
//!
//! [`OAuth2::authorize`] makes the link, [`OAuth2::finish`] checks what comes back and trades it for a
//! [`Token`], and [`Http::user`] sends requests with it.
//!
//! ```no_run
//! use kido_core::http::Http;
//! use kido_core::model::OAuth2Scope;
//! use kido_core::oauth2::{Callback, Login, OAuth2};
//!
//! # async fn example(callback: Callback) -> kido_core::Result {
//! let http = Http::new("");
//! let oauth = OAuth2::new(&http, 1234.into(), "client secret", "https://example.com/callback");
//!
//! // When the user clicks "Log in", keep `login` in their session and send them to `url`.
//! let (url, login) = oauth.authorize([OAuth2Scope::Identify, OAuth2Scope::Guilds]).start()?;
//!
//! // When Discord sends them back. `Callback` reads the query of that request.
//! let token = oauth.finish(login, callback).await?;
//! let user = http.user(&token.access_token).get_my_user().await?;
//! # Ok(())
//! # }
//! ```
//!
//! Keep the [`Login`] on your server or in an encrypted cookie, tied to the browser that started it. The
//! `state` in it is what stops somebody else from finishing a login in the name of your user.

use std::fmt;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use hyper::Method;
use ring::digest::{SHA256, digest};
use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::json;

use crate::http::{Http, HttpError, encode};
use crate::model::{
    ApplicationId, Guild, GuildId, InstallationKind, OAuth2Scope, Permissions, Secret, Timestamp, Webhook,
};

const AUTHORIZE_URL: &str = "https://discord.com/oauth2/authorize";
const ISSUER: &str = "https://discord.com";

/// Why a login failed.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum OAuth2Error {
    /// The answer does not belong to this login. Somebody may be trying to trick the user.
    #[error("the login was not started by this browser, or it was already finished")]
    WrongState,
    /// The answer names a sender other than Discord.
    #[error("the answer does not come from Discord")]
    WrongIssuer,
    /// The user or Discord said no.
    #[error("Discord did not authorize the login: {error}")]
    Denied {
        /// Discord's name for the reason, such as `access_denied`.
        error: String,
        /// More about it.
        description: Option<String>,
    },
    /// The answer has no code.
    #[error("the answer has no code")]
    NoCode,
    /// The operating system gave no random numbers.
    #[error("no random numbers available")]
    NoRandomness,
    /// The request to Discord failed.
    #[error(transparent)]
    Http(#[from] HttpError),
}

/// Your application as an OAuth2 client. Clones share rate limits.
#[derive(Clone)]
pub struct OAuth2 {
    /// Sends the client's own credentials instead of a bot token.
    http: Http,
    client_id: ApplicationId,
    redirect_uri: Box<str>,
}

// The client secret is in none of these.
impl fmt::Debug for OAuth2 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OAuth2")
            .field("client_id", &self.client_id)
            .field("redirect_uri", &self.redirect_uri)
            .finish_non_exhaustive()
    }
}

impl OAuth2 {
    /// The client secret and the redirect URI are in the Developer Portal under OAuth2.
    ///
    /// It shares the connections of `http`, whose bot token is not used.
    pub fn new(http: &Http, client_id: ApplicationId, client_secret: &str, redirect_uri: &str) -> Self {
        let credentials = base64::engine::general_purpose::STANDARD.encode(format!("{client_id}:{client_secret}"));
        Self { http: http.authorized_with("Basic", &credentials), client_id, redirect_uri: redirect_uri.into() }
    }

    /// Starts a login that asks for these scopes.
    pub fn authorize(&self, scopes: impl IntoIterator<Item = OAuth2Scope>) -> Authorize<'_> {
        Authorize {
            client: self,
            scopes: scopes.into_iter().collect(),
            prompt: None,
            permissions: None,
            guild: None,
            install: None,
            pkce: true,
        }
    }

    /// Checks the answer to a login and trades its code for tokens. Each login works once.
    pub async fn finish(&self, login: Login, callback: Callback) -> Result<Token, OAuth2Error> {
        if login.state.expose().is_empty() || callback.state.as_ref() != Some(&login.state) {
            return Err(OAuth2Error::WrongState);
        }
        if callback.iss.is_some_and(|issuer| issuer != ISSUER) {
            return Err(OAuth2Error::WrongIssuer);
        }
        if let Some(error) = callback.error {
            return Err(OAuth2Error::Denied { error, description: callback.error_description });
        }
        let code = callback.code.ok_or(OAuth2Error::NoCode)?;
        let mut body = json!({ "grant_type": "authorization_code", "code": code, "redirect_uri": self.redirect_uri });
        if let Some(verifier) = &login.verifier {
            body["code_verifier"] = json!(verifier);
        }
        Ok(self.token(&body).await?)
    }

    /// Trades a refresh token for new tokens. The old ones stop working.
    pub async fn refresh(&self, refresh_token: &Secret) -> Result<Token, HttpError> {
        self.token(&json!({ "grant_type": "refresh_token", "refresh_token": refresh_token })).await
    }

    /// Ends the authorization of an access or refresh token.
    ///
    /// Discord then revokes every token that your application has for this user.
    pub async fn revoke(&self, token: &Secret) -> Result<(), HttpError> {
        self.http
            .request(Method::POST, "/oauth2/token/revoke", &[])
            .urlencoded(&json!({ "token": token }))
            .empty::<()>()
            .await
    }

    /// A token for the application's owner, for tests and for updating commands without a bot token.
    ///
    /// Applications of a team only get `identify` and `applications.commands.update`.
    pub async fn client_credentials(&self, scopes: impl IntoIterator<Item = OAuth2Scope>) -> Result<Token, HttpError> {
        let scopes: Vec<_> = scopes.into_iter().collect();
        self.token(&json!({ "grant_type": "client_credentials", "scope": join(&scopes) })).await
    }

    async fn token(&self, body: &serde_json::Value) -> Result<Token, HttpError> {
        self.http.request(Method::POST, "/oauth2/token", &[]).urlencoded(body).json::<_, ()>().await
    }
}

/// How often Discord asks a user who has already agreed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Prompt {
    /// Every time.
    Consent,
    /// Only if a scope is new.
    None,
}

/// Settings for a login. Made by [`OAuth2::authorize`].
#[derive(Clone, Debug)]
#[must_use = "`start` makes the link"]
pub struct Authorize<'a> {
    client: &'a OAuth2,
    scopes: Vec<OAuth2Scope>,
    prompt: Option<Prompt>,
    permissions: Option<Permissions>,
    guild: Option<(GuildId, bool)>,
    install: Option<InstallationKind>,
    pkce: bool,
}

impl Authorize<'_> {
    /// Whether to ask users again who have already agreed.
    pub fn prompt(mut self, prompt: Prompt) -> Self {
        self.prompt = Some(prompt);
        self
    }

    /// Permissions to ask for with the `bot` scope.
    pub fn permissions(mut self, permissions: Permissions) -> Self {
        self.permissions = Some(permissions);
        self
    }

    /// Picks the guild for the `bot` scope. The user can still change it.
    pub fn guild(mut self, guild: GuildId) -> Self {
        self.guild = Some((guild, false));
        self
    }

    /// Picks the guild for the `bot` scope and does not let the user change it.
    pub fn only_guild(mut self, guild: GuildId) -> Self {
        self.guild = Some((guild, true));
        self
    }

    /// Whether the application is installed to a guild or to the user, with `applications.commands`.
    pub fn install(mut self, kind: InstallationKind) -> Self {
        self.install = Some(kind);
        self
    }

    /// Leaves out PKCE, the proof that whoever finishes the login also started it.
    ///
    /// Discord refuses it together with `role_connections.write`, so Kido leaves it out there by itself.
    pub fn without_pkce(mut self) -> Self {
        self.pkce = false;
        self
    }

    /// Makes the link to send the user to, and the [`Login`] to keep until they come back.
    pub fn start(self) -> Result<(String, Login), OAuth2Error> {
        let pkce = self.pkce && !self.scopes.contains(&OAuth2Scope::RoleConnectionsWrite);
        let login = Login { state: random()?, verifier: pkce.then(random).transpose()? };
        let mut query = json!({
            "client_id": self.client.client_id,
            "redirect_uri": self.client.redirect_uri,
            "response_type": "code",
            "scope": join(&self.scopes),
            "state": login.state,
        });
        if let Some(verifier) = &login.verifier {
            let challenge = URL_SAFE_NO_PAD.encode(digest(&SHA256, verifier.expose().as_bytes()));
            query["code_challenge"] = json!(challenge);
            query["code_challenge_method"] = json!("S256");
        }
        if let Some(prompt) = self.prompt {
            query["prompt"] = json!(if prompt == Prompt::Consent { "consent" } else { "none" });
        }
        if let Some(permissions) = self.permissions {
            query["permissions"] = json!(permissions);
        }
        if let Some((guild, fixed)) = self.guild {
            query["guild_id"] = json!(guild);
            query["disable_guild_select"] = json!(fixed);
        }
        if let Some(install) = self.install {
            query["integration_type"] = json!(install);
        }
        Ok((format!("{AUTHORIZE_URL}?{}", encode(&query)?), login))
    }
}

/// 256 random bits as text that needs no escaping.
fn random() -> Result<Secret, OAuth2Error> {
    let mut bytes = [0; 32];
    SystemRandom::new().fill(&mut bytes).map_err(|_| OAuth2Error::NoRandomness)?;
    Ok(URL_SAFE_NO_PAD.encode(bytes).into())
}

fn join(scopes: &[OAuth2Scope]) -> String {
    scopes.iter().map(OAuth2Scope::as_str).collect::<Vec<_>>().join(" ")
}

/// A login that waits for the user to come back. It can be serialized into their session.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Login {
    state: Secret,
    verifier: Option<Secret>,
}

impl Login {
    /// The random value that Discord repeats in its answer. Use it to find the login of a [`Callback`]
    /// again, but only among those of the same browser.
    pub fn state(&self) -> &Secret {
        &self.state
    }
}

/// The query Discord adds to your redirect URI. Web frameworks can read it, such as `axum` with
/// `Query<Callback>`.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct Callback {
    /// Trades for the tokens. Works once and for a short time.
    pub code: Option<Secret>,
    /// Has to be the one of the [`Login`]. [`OAuth2::finish`] checks it.
    pub state: Option<Secret>,
    /// Why there is no code.
    pub error: Option<String>,
    /// More about the error.
    pub error_description: Option<String>,
    /// Who sent the answer.
    pub iss: Option<String>,
}

/// What a login gives you.
///
/// Serializing it writes the real tokens, so encrypt them where you store them.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[non_exhaustive]
pub struct Token {
    /// Goes to [`Http::user`].
    pub access_token: Secret,
    /// Goes to [`OAuth2::refresh`]. Missing for [`OAuth2::client_credentials`].
    pub refresh_token: Option<Secret>,
    /// When the access token stops working.
    pub expires_at: Timestamp,
    /// What the user agreed to.
    pub scopes: Vec<OAuth2Scope>,
    /// Who the user is, signed by Discord. Needs the `openid` scope. Kido does not check the signature,
    /// which is not needed for a token that comes straight from Discord.
    pub id_token: Option<Secret>,
    /// Where the bot was added. Needs the `bot` scope.
    pub guild: Option<Box<Guild>>,
    /// The new webhook. Needs the `webhook.incoming` scope.
    pub webhook: Option<Box<Webhook>>,
}

impl Token {
    /// Whether the access token has expired.
    pub fn expired(&self) -> bool {
        self.expires_at <= Timestamp::now()
    }
}

// Reads both what Discord sends and what `Serialize` wrote.
impl<'de> Deserialize<'de> for Token {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct Answer {
            access_token: Secret,
            refresh_token: Option<Secret>,
            #[serde(default)]
            expires_in: u64,
            expires_at: Option<Timestamp>,
            #[serde(default)]
            scope: String,
            scopes: Option<Vec<OAuth2Scope>>,
            id_token: Option<Secret>,
            guild: Option<Box<Guild>>,
            webhook: Option<Box<Webhook>>,
        }
        let answer = Answer::deserialize(deserializer)?;
        let lifetime = Duration::from_secs(answer.expires_in);
        Ok(Self {
            access_token: answer.access_token,
            refresh_token: answer.refresh_token,
            expires_at: answer.expires_at.unwrap_or_else(|| Timestamp::now() + lifetime),
            scopes: answer.scopes.unwrap_or_else(|| answer.scope.split_whitespace().map(Into::into).collect()),
            id_token: answer.id_token,
            guild: answer.guild,
            webhook: answer.webhook,
        })
    }
}
