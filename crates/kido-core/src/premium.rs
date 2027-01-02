//! What users and servers have bought.
//!
//! ```
//! use kido_core::Result;
//! use kido_core::context::BaseContext;
//! use kido_core::handler::State;
//! use kido_core::model::SkuId;
//! use kido_core::premium::HasSku;
//!
//! /// Use it with `#[command(middleware = HasPremium)]`.
//! type HasPremium = HasSku<1234567890>;
//!
//! async fn limit<S: State>(ctx: &BaseContext<S>) -> Result<usize> {
//!     Ok(if ctx.has_sku(SkuId::new(1234567890)).await? { 100 } else { 10 })
//! }
//! # let _ = std::any::TypeId::of::<HasPremium>();
//! ```
//!
//! Users without it see a button to buy it. During development,
//! [`ClientBuilder::unlock_premium`](crate::client::ClientBuilder::unlock_premium) gives everything to everyone. To
//! test the real thing, make test entitlements with
//! [`Http::create_test_entitlement`](crate::http::Http::create_test_entitlement).

use crate::Result;
use crate::client::Client;
use crate::context::BaseContext;
use crate::denied::Denied;
use crate::handler::State;
use crate::http::HttpError;
use crate::middleware::{Flow, Middleware};
use crate::model::query::ListEntitlementsQuery;
use crate::model::*;

/// Whether it can be used now.
fn is_active(entitlement: &Entitlement, now: Timestamp) -> bool {
    !entitlement.deleted
        && !entitlement.consumed
        && entitlement.starts_at.is_none_or(|start| start <= now)
        && entitlement.ends_at.is_none_or(|end| end > now)
}

impl<S: State> BaseContext<S> {
    /// What the user and the server have bought and can use now. Discord sends it with interactions. For prefix
    /// commands, this asks Discord.
    pub async fn entitlements(&self) -> Result<Vec<Entitlement>> {
        let now = self.client().clock().now();
        let mut all = match self.interaction() {
            Some(interaction) => interaction.entitlements.clone(),
            None => {
                let mut all = self.client().entitlements_of(self.user().id).await?;
                if let Some(guild) = self.guild_id() {
                    all.extend(self.client().entitlements_of_guild(guild).await?);
                }
                all
            }
        };
        all.retain(|entitlement| is_active(entitlement, now));
        Ok(all)
    }

    /// Whether the user or the server has bought this.
    pub async fn has_sku(&self, sku: SkuId) -> Result<bool> {
        Ok(self.client().shared().premium_unlocked
            || self.entitlements().await?.iter().any(|entitlement| entitlement.sku_id == sku))
    }
}

impl<S> Client<S> {
    /// What a user has bought for themselves.
    pub async fn entitlements_of(&self, user: UserId) -> Result<Vec<Entitlement>, HttpError> {
        self.entitlements(ListEntitlementsQuery::new().user_id(user)).await
    }

    /// What was bought for a guild.
    pub async fn entitlements_of_guild(&self, guild: GuildId) -> Result<Vec<Entitlement>, HttpError> {
        self.entitlements(ListEntitlementsQuery::new().guild_id(guild)).await
    }

    async fn entitlements(&self, query: ListEntitlementsQuery) -> Result<Vec<Entitlement>, HttpError> {
        let now = self.clock().now();
        let mut all = self.http().all_entitlements(self.application_id(), query.exclude_ended(true)).all().await?;
        all.retain(|entitlement| is_active(entitlement, now));
        Ok(all)
    }
}

/// Only runs if the user or the server has bought this. Others see a button to buy it.
#[derive(Debug)]
pub struct HasSku<const ID: u64>;

impl<S: State, const ID: u64> Middleware<S> for HasSku<ID> {
    type Output = ();

    async fn call(ctx: &BaseContext<S>) -> Result<Flow> {
        let sku = SkuId::new(ID);
        if ctx.has_sku(sku).await? { Ok(Flow::Continue(())) } else { ctx.deny(Denied::NotPremium(sku)).await }
    }
}
