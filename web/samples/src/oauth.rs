//! Logging in with Discord.

use axum::extract::Query;
use axum::response::Redirect;
use kido::client::Client;
use kido::model::{OAuth2Scope, Secret};
use kido::oauth2::{Callback, Login, OAuth2, Token};

fn setup(client: &Client<()>) -> kido::Result<OAuth2> {
    // #region setup
    let oauth = OAuth2::new(
        client.http(),
        client.application_id(),
        &std::env::var("DISCORD_CLIENT_SECRET")?,
        "https://example.com/callback",
    );
    // #endregion
    Ok(oauth)
}

fn save(_: &Login) {}

fn saved() -> kido::Result<Login> {
    Err("there is no login in this session".into())
}

// #region login
async fn login(oauth: OAuth2) -> kido::Result<Redirect> {
    let scopes = [OAuth2Scope::Identify, OAuth2Scope::Guilds];
    let (url, login) = oauth.authorize(scopes).start()?;
    // Into the session of this browser, for example an encrypted cookie.
    save(&login);
    Ok(Redirect::to(&url))
}
// #endregion

// #region callback
async fn callback(
    oauth: OAuth2,
    Query(callback): Query<Callback>,
) -> kido::Result<Token> {
    // Take it out of the session, so that it cannot be used again.
    let login = saved()?;
    Ok(oauth.finish(login, callback).await?)
}
// #endregion

async fn act(client: &Client<()>, access_token: &Secret) -> kido::Result {
    // #region user
    let user = client.http().user(access_token);
    let me = user.get_my_user().await?;
    let guilds = user.list_my_guilds().await?;
    println!("{} is in {} servers", me.username, guilds.len());
    // #endregion
    Ok(())
}

async fn refresh(oauth: &OAuth2, token: Token) -> kido::Result {
    // #region refresh
    if let (true, Some(refresh)) = (token.expired(), &token.refresh_token) {
        let new = oauth.refresh(refresh).await?;
        println!("valid until {:?}", new.expires_at);
    }
    // #endregion
    Ok(())
}
