//! Logging in and acting for a user, against a fake Discord.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a failure here is a failed test")]

use std::collections::HashMap;

use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use kido_core::http::{Http, HttpError};
use kido_core::model::{GuildId, OAuth2Scope, Secret, Timestamp};
use kido_core::oauth2::{Callback, Login, OAuth2, OAuth2Error, Prompt, Token};
use kido_test::{FakeDiscord, Reply};
use serde_json::{Value, json};

const SECRET: &str = "client-secret";

async fn start() -> (FakeDiscord, Http, OAuth2) {
    let discord = FakeDiscord::start().await;
    let http = Http::builder("bot.token").base_url(discord.rest.url()).build();
    let oauth = OAuth2::new(&http, 7.into(), SECRET, "https://example.com/callback?a=b");
    (discord, http, oauth)
}

fn pairs(text: &str) -> HashMap<String, String> {
    let decode = |text: &str| percent_encoding::percent_decode_str(text).decode_utf8().unwrap().into_owned();
    text.split('&').map(|pair| pair.split_once('=').unwrap()).map(|(key, value)| (decode(key), decode(value))).collect()
}

fn callback(value: Value) -> Callback {
    serde_json::from_value(value).unwrap()
}

fn answer(login: &Login) -> Callback {
    callback(json!({ "code": "the-code", "state": login.state(), "iss": "https://discord.com" }))
}

fn tokens() -> Reply {
    Reply::json(json!({
        "token_type": "Bearer", "access_token": "access-1", "refresh_token": "refresh-1", "expires_in": 604800,
        "scope": "identify sdk.social_layer",
    }))
}

#[tokio::test]
async fn a_login_proves_itself_with_state_and_pkce() {
    let (discord, http, oauth) = start().await;
    let (url, login) = oauth
        .authorize([OAuth2Scope::Identify, OAuth2Scope::Guilds])
        .prompt(Prompt::None)
        .only_guild(GuildId::new(5))
        .start()
        .unwrap();
    let (page, query) = url.split_once('?').unwrap();
    let query = pairs(query);
    assert_eq!(page, "https://discord.com/oauth2/authorize");
    assert_eq!(query["client_id"], "7");
    assert_eq!(query["redirect_uri"], "https://example.com/callback?a=b");
    assert_eq!(query["scope"], "identify guilds");
    assert_eq!((query["prompt"].as_str(), query["guild_id"].as_str()), ("none", "5"));
    assert_eq!(query["disable_guild_select"], "true");
    assert_eq!(query["code_challenge_method"], "S256");

    // It survives a trip through the user's session.
    let login: Login = serde_json::from_str(&serde_json::to_string(&login).unwrap()).unwrap();
    discord.rest.once("POST", "/oauth2/token", tokens());
    let answer = answer(&login);
    let token = oauth.finish(login, answer).await.unwrap();
    let request = discord.rest.take("POST", "/oauth2/token").await;
    assert_eq!(request.header("content-type"), Some("application/x-www-form-urlencoded"));
    let basic = format!("Basic {}", STANDARD.encode(format!("7:{SECRET}")));
    assert_eq!(request.header("authorization"), Some(basic.as_str()));
    let body = pairs(std::str::from_utf8(&request.body).unwrap());
    assert_eq!((body["grant_type"].as_str(), body["code"].as_str()), ("authorization_code", "the-code"));
    assert_eq!(body["redirect_uri"], "https://example.com/callback?a=b");
    let digest = ring::digest::digest(&ring::digest::SHA256, body["code_verifier"].as_bytes());
    assert_eq!(URL_SAFE_NO_PAD.encode(digest), query["code_challenge"]);
    assert_eq!(body["code_verifier"].len(), 43);

    assert_eq!(token.scopes, [OAuth2Scope::Identify, "sdk.social_layer".into()]);
    assert!(!token.expired() && token.expires_at > Timestamp::from_secs(Timestamp::now().as_secs() + 604_000));
    let stored: Token = serde_json::from_str(&serde_json::to_string(&token).unwrap()).unwrap();
    assert_eq!(stored, token);

    http.user(&token.access_token).get_my_user().await.unwrap();
    let request = discord.rest.take("GET", "/users/@me").await;
    assert_eq!(request.header("authorization"), Some("Bearer access-1"));
}

#[tokio::test]
async fn answers_that_do_not_belong_to_the_login_are_refused_before_anything_is_sent() {
    let (discord, _, oauth) = start().await;
    let login = || oauth.authorize([OAuth2Scope::Identify]).start().unwrap().1;
    assert_ne!(login().state(), login().state());

    let refused = async |change: Value| {
        let login = login();
        let mut answer = json!({ "code": "x", "state": login.state() });
        answer.as_object_mut().unwrap().extend(change.as_object().unwrap().clone());
        oauth.finish(login, callback(answer)).await.unwrap_err()
    };
    assert!(matches!(refused(json!({ "state": "forged" })).await, OAuth2Error::WrongState));
    assert!(matches!(refused(json!({ "state": null })).await, OAuth2Error::WrongState));
    assert!(matches!(refused(json!({ "iss": "https://evil.example" })).await, OAuth2Error::WrongIssuer));
    assert!(matches!(refused(json!({ "code": null })).await, OAuth2Error::NoCode));
    let denied = refused(json!({ "code": null, "error": "access_denied", "error_description": "No" })).await;
    assert!(matches!(denied, OAuth2Error::Denied { error, .. } if error == "access_denied"));

    // A login that was emptied must not match an answer without a state.
    let empty: Login = serde_json::from_value(json!({ "state": "", "verifier": null })).unwrap();
    let error = oauth.finish(empty, callback(json!({ "code": "x", "state": "" }))).await.unwrap_err();
    assert!(matches!(error, OAuth2Error::WrongState));
    assert!(discord.rest.received("POST", "/oauth2/token").is_empty());
}

#[tokio::test]
async fn linked_roles_do_without_pkce() {
    let (_discord, _, oauth) = start().await;
    let (url, _) = oauth.authorize([OAuth2Scope::RoleConnectionsWrite]).start().unwrap();
    assert!(!url.contains("code_challenge") && url.contains("state="));
}

#[tokio::test]
async fn tokens_can_be_refreshed_and_revoked() {
    let (discord, _, oauth) = start().await;
    discord.rest.always("POST", "/oauth2/token", tokens());
    discord.rest.always("POST", "/oauth2/token/revoke", Reply::status(200));
    let body = async |path| pairs(std::str::from_utf8(&discord.rest.take("POST", path).await.body).unwrap());

    let token = oauth.refresh(&"old".into()).await.unwrap();
    assert_eq!(body("/oauth2/token").await["refresh_token"], "old");
    oauth.revoke(&token.access_token).await.unwrap();
    assert_eq!(body("/revoke").await["token"], "access-1");
    oauth.client_credentials([OAuth2Scope::ApplicationsCommandsUpdate]).await.unwrap();
    let sent = body("/oauth2/token").await;
    assert_eq!(
        (sent["grant_type"].as_str(), sent["scope"].as_str()),
        ("client_credentials", "applications.commands.update")
    );
}

#[tokio::test]
async fn errors_and_debug_output_hold_no_secrets() {
    let (discord, http, oauth) = start().await;
    let invalid = json!({ "error": "invalid_grant", "error_description": "Invalid \"code\" in request." });
    discord.rest.always("POST", "/oauth2/token", Reply::status(400).body(invalid));
    let (_, login) = oauth.authorize([OAuth2Scope::Identify]).start().unwrap();
    let state = login.state().expose().to_owned();
    let answer = answer(&login);
    let mut seen = format!("{oauth:?} {login:?} {answer:?} {http:?}");
    let error = oauth.finish(login, answer).await.unwrap_err();
    assert_eq!(error.to_string(), "POST /oauth2/token failed with 400: invalid_grant: Invalid \"code\" in request.");
    discord.rest.once("POST", "/oauth2/token", tokens());
    let token = oauth.refresh(&"refresh-0".into()).await.unwrap();
    seen += &format!("{error:?} {token:?} {:?}", http.user(&token.access_token));
    for secret in [SECRET, &state, "the-code", "access-1", "refresh-0", "refresh-1", "bot.token"] {
        assert!(!seen.contains(secret), "{secret} in {seen}");
    }
}

#[tokio::test]
async fn a_dead_user_token_does_not_stop_the_bot() {
    let (discord, http, _) = start().await;
    discord.rest.always("GET", "/users/@me/guilds", Reply::status(401));
    let user = http.user(&Secret::from("expired"));
    for _ in 0..3 {
        assert!(user.list_my_guilds().await.is_err());
    }
    assert!(matches!(user.list_my_guilds().await, Err(HttpError::InvalidToken)));
    http.get_my_user().await.unwrap();
}
