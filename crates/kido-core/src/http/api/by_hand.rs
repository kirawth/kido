use super::super::request::Form;
use super::*;

/// Methods whose bodies the spec only describes as forms.
impl Http {
    /// Answers an interaction. It has to arrive within 3 seconds.
    ///
    /// `POST /interactions/{interaction_id}/{interaction_token}/callback`
    pub fn create_interaction_response(
        &self,
        interaction_id: InteractionId,
        token: &InteractionToken,
        body: InteractionResponse,
    ) -> Request<()> {
        self.interaction_callback(interaction_id, token).message(body).empty()
    }

    /// Answers an interaction and returns the message this creates.
    ///
    /// `POST /interactions/{interaction_id}/{interaction_token}/callback?with_response=true`
    pub fn create_interaction_response_with_result(
        &self,
        interaction_id: InteractionId,
        token: &InteractionToken,
        body: InteractionResponse,
    ) -> Request<InteractionCallbackResponse> {
        self.interaction_callback(interaction_id, token)
            .query(serde_json::json!({ "with_response": true }))
            .message(body)
            .json()
    }

    fn interaction_callback(&self, interaction_id: InteractionId, token: &InteractionToken) -> Builder {
        self.request(
            Method::POST,
            "/interactions/{interaction_id}/{interaction_token}/callback",
            &[&interaction_id, &token.expose()],
        )
    }

    /// Create guild sticker.
    ///
    /// `POST /guilds/{guild_id}/stickers`
    pub fn create_guild_sticker(&self, guild_id: GuildId, body: CreateSticker) -> Request<Sticker> {
        let mut form = Form::new();
        form.text("name", &body.name);
        form.text("description", &body.description);
        form.text("tags", &body.tags);
        form.file("file", &body.file);
        self.request(Method::POST, "/guilds/{guild_id}/stickers", &[&guild_id]).form(form).json()
    }

    /// Uploads a file that Activities can use for a while.
    ///
    /// `POST /applications/{application_id}/attachment`
    pub fn upload_application_attachment(
        &self,
        application_id: ApplicationId,
        file: &File,
    ) -> Request<ApplicationAttachment> {
        let mut form = Form::new();
        form.file("file", file);
        self.request(Method::POST, "/applications/{application_id}/attachment", &[&application_id]).form(form).json()
    }

    /// Replaces the users who may accept an invite. Discord processes the list in the background,
    /// see [`Http::get_invite_target_users_job_status`].
    ///
    /// `PUT /invites/{code}/target-users`
    pub fn update_invite_target_users(&self, code: &str, users: &[UserId]) -> Request<()> {
        let mut list = String::from("user_id\n");
        for user in users {
            list.push_str(&user.to_string());
            list.push('\n');
        }
        let mut form = Form::new();
        form.file("target_users_file", &File::new("users.csv", list));
        self.request(Method::PUT, "/invites/{code}/target-users", &[&code]).form(form).empty()
    }
}

impl UserHttp {
    /// Uploads a file that Activities can use for a while.
    ///
    /// `POST /applications/{application_id}/attachment`
    pub fn upload_application_attachment(
        &self,
        application_id: ApplicationId,
        file: &File,
    ) -> Request<ApplicationAttachment> {
        self.0.upload_application_attachment(application_id, file)
    }
}

/// Methods that the docs describe and the spec leaves out.
impl Http {
    /// Lists what the application sells.
    ///
    /// Every subscription shows up twice. Use the one with [`SkuType::Subscription`].
    ///
    /// `GET /applications/{application_id}/skus`
    pub fn list_skus(&self, application_id: ApplicationId) -> Request<Vec<Sku>> {
        self.request(Method::GET, "/applications/{application_id}/skus", &[&application_id]).json()
    }
}
