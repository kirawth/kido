//! What a bot can do in the channel besides sound.

use super::call::Call;
use crate::http::HttpError;
use crate::model::body::{
    CreateStageInstance, SendSoundboardSound, UpdateSelfVoiceState, UpdateVoiceChannelStatus, UpdateVoiceState,
};
use crate::model::{ChannelId, SoundboardSound, StageInstance, Timestamp, UserId};

/// Stages, the soundboard and the line under the channel's name.
impl Call {
    /// Where the bot is, or is on its way to.
    fn place(&self) -> ChannelId {
        self.channel().unwrap_or_else(|| self.0.wants.borrow().channel)
    }

    /// Opens the stage for an audience, with this topic. Needs to be a moderator of the stage.
    pub async fn start_stage(&self, topic: impl Into<String>) -> Result<StageInstance, HttpError> {
        self.0.http.create_stage_instance(CreateStageInstance::new(topic.into(), self.place())).await
    }

    /// Closes the stage for everybody.
    pub async fn end_stage(&self) -> Result<(), HttpError> {
        self.0.http.delete_stage_instance(self.place()).await
    }

    /// Goes from the audience of a stage to its speakers. Needs [`MUTE_MEMBERS`](crate::model::Permissions::MUTE_MEMBERS),
    /// otherwise [`Call::ask_to_speak`].
    pub async fn speak_on_stage(&self) -> Result<(), HttpError> {
        let state = UpdateSelfVoiceState::new().channel_id(self.place()).suppress(false);
        self.0.http.update_self_voice_state(self.guild(), state).await
    }

    /// Raises the bot's hand, so that a moderator can let it speak. Needs
    /// [`REQUEST_TO_SPEAK`](crate::model::Permissions::REQUEST_TO_SPEAK).
    pub async fn ask_to_speak(&self) -> Result<(), HttpError> {
        let state = UpdateSelfVoiceState::new().channel_id(self.place()).request_to_speak_timestamp(Timestamp::now());
        self.0.http.update_self_voice_state(self.guild(), state).await
    }

    /// Goes back to the audience.
    pub async fn leave_stage(&self) -> Result<(), HttpError> {
        let state = UpdateSelfVoiceState::new().channel_id(self.place()).suppress(true);
        self.0.http.update_self_voice_state(self.guild(), state).await
    }

    /// Lets somebody in the audience of a stage speak, or sends them back to it. Needs
    /// [`MUTE_MEMBERS`](crate::model::Permissions::MUTE_MEMBERS).
    pub async fn let_speak(&self, user: impl Into<UserId>, may_speak: bool) -> Result<(), HttpError> {
        let state = UpdateVoiceState::new().channel_id(self.place()).suppress(!may_speak);
        self.0.http.update_voice_state(self.guild(), user.into(), state).await
    }

    /// Plays a sound of the soundboard for everybody, from this guild, another one of the bot, or Discord's own. Needs
    /// [`USE_SOUNDBOARD`](crate::model::Permissions::USE_SOUNDBOARD), and the bot may not be deafened, so it has to
    /// [listen](Call::listen).
    pub async fn play_soundboard(&self, sound: &SoundboardSound) -> Result<(), HttpError> {
        let mut body = SendSoundboardSound::new(sound.sound_id);
        if let Some(guild) = sound.guild_id.filter(|guild| *guild != self.guild()) {
            body = body.source_guild_id(guild);
        }
        self.0.http.send_soundboard_sound(self.place(), body).await
    }

    /// Sets the line under the name of the channel, such as the song that plays. Empty text takes it away. Needs
    /// [`SET_VOICE_CHANNEL_STATUS`](crate::model::Permissions::SET_VOICE_CHANNEL_STATUS).
    pub async fn set_status(&self, text: impl Into<String>) -> Result<(), HttpError> {
        self.0.http.update_voice_channel_status(self.place(), UpdateVoiceChannelStatus::new().status(text.into())).await
    }
}
