// Written by spec/generate.py. Edit spec/config.py instead of this file.

use super::*;

impl Http {
    /// Get gateway.
    ///
    /// `GET /gateway`
    pub fn get_gateway(&self) -> Request<GatewayInfo> {
        self.request(Method::GET, "/gateway", &[]).json()
    }

    /// Get gateway bot.
    ///
    /// `GET /gateway/bot`
    pub fn get_gateway_bot(&self) -> Request<GatewayBotInfo> {
        self.request(Method::GET, "/gateway/bot", &[]).json()
    }

    /// List default soundboard sounds.
    ///
    /// `GET /soundboard-default-sounds`
    pub fn list_default_soundboard_sounds(&self) -> Request<Vec<SoundboardSound>> {
        self.request(Method::GET, "/soundboard-default-sounds", &[]).json()
    }

    /// List sticker packs.
    ///
    /// `GET /sticker-packs`
    pub fn list_sticker_packs(&self) -> Request<StickerPacks> {
        self.request(Method::GET, "/sticker-packs", &[]).json()
    }

    /// Get sticker pack.
    ///
    /// `GET /sticker-packs/{pack_id}`
    pub fn get_sticker_pack(&self, pack_id: StickerPackId) -> Request<StickerPack> {
        self.request(Method::GET, "/sticker-packs/{pack_id}", &[&pack_id]).json()
    }

    /// Get sticker.
    ///
    /// `GET /stickers/{sticker_id}`
    pub fn get_sticker(&self, sticker_id: StickerId) -> Request<Sticker> {
        self.request(Method::GET, "/stickers/{sticker_id}", &[&sticker_id]).json()
    }

    /// List voice regions.
    ///
    /// `GET /voice/regions`
    pub fn list_voice_regions(&self) -> Request<Vec<VoiceRegion>> {
        self.request(Method::GET, "/voice/regions", &[]).json()
    }
}
