use super::{ApplicationId, SkuFlags, SkuId};

int_enum! {
    /// What kind of offer an SKU is.
    pub enum SkuType {
        Durable = 2,
        Consumable = 3,
        Subscription = 5,
        SubscriptionGroup = 6,
    }
}

object! {
    /// Something users can buy in the app.
    pub struct Sku {
        pub id: SkuId,
        #[serde(rename = "type")]
        pub kind: SkuType,
        pub application_id: ApplicationId,
        pub name: String,
        /// Part of the link to the offer, made from its name.
        pub slug: String,
        pub flags: SkuFlags,
    }
}
