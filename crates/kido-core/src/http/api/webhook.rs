// Written by spec/generate.py. Edit spec/config.py instead of this file.

use super::*;

impl Http {
    /// Get webhook.
    ///
    /// `GET /webhooks/{webhook_id}`
    pub fn get_webhook(&self, webhook_id: WebhookId) -> Request<Webhook> {
        self.request(Method::GET, "/webhooks/{webhook_id}", &[&webhook_id]).json()
    }

    /// Delete webhook.
    ///
    /// `DELETE /webhooks/{webhook_id}`
    pub fn delete_webhook(&self, webhook_id: WebhookId) -> Request<()> {
        self.request(Method::DELETE, "/webhooks/{webhook_id}", &[&webhook_id]).empty()
    }

    /// Update webhook.
    ///
    /// `PATCH /webhooks/{webhook_id}`
    pub fn update_webhook(&self, webhook_id: WebhookId, body: UpdateWebhook) -> Request<Webhook> {
        self.request(Method::PATCH, "/webhooks/{webhook_id}", &[&webhook_id]).body(&body).json()
    }

    /// Get webhook by token.
    ///
    /// `GET /webhooks/{webhook_id}/{webhook_token}`
    pub fn get_webhook_by_token(&self, webhook_id: WebhookId, webhook_token: &str) -> Request<Webhook> {
        self.request(Method::GET, "/webhooks/{webhook_id}/{webhook_token}", &[&webhook_id, &webhook_token]).json()
    }

    /// Execute webhook.
    ///
    /// `POST /webhooks/{webhook_id}/{webhook_token}`
    ///
    /// Optional parameters: [`ExecuteWebhookQuery`], passed with [`Request::query`].
    pub fn execute_webhook(
        &self,
        webhook_id: WebhookId,
        webhook_token: &str,
        body: ExecuteWebhook,
    ) -> Request<Option<Message>, ExecuteWebhookQuery> {
        self.request(Method::POST, "/webhooks/{webhook_id}/{webhook_token}", &[&webhook_id, &webhook_token])
            .message(body)
            .optional()
    }

    /// Delete webhook by token.
    ///
    /// `DELETE /webhooks/{webhook_id}/{webhook_token}`
    pub fn delete_webhook_by_token(&self, webhook_id: WebhookId, webhook_token: &str) -> Request<()> {
        self.request(Method::DELETE, "/webhooks/{webhook_id}/{webhook_token}", &[&webhook_id, &webhook_token]).empty()
    }

    /// Update webhook by token.
    ///
    /// `PATCH /webhooks/{webhook_id}/{webhook_token}`
    pub fn update_webhook_by_token(
        &self,
        webhook_id: WebhookId,
        webhook_token: &str,
        body: UpdateWebhookByToken,
    ) -> Request<Webhook> {
        self.request(Method::PATCH, "/webhooks/{webhook_id}/{webhook_token}", &[&webhook_id, &webhook_token])
            .body(&body)
            .json()
    }

    /// Execute github compatible webhook.
    ///
    /// `POST /webhooks/{webhook_id}/{webhook_token}/github`
    ///
    /// Optional parameters: [`ExecuteGithubCompatibleWebhookQuery`], passed with [`Request::query`].
    pub fn execute_github_compatible_webhook(
        &self,
        webhook_id: WebhookId,
        webhook_token: &str,
        body: &serde_json::Value,
    ) -> Request<(), ExecuteGithubCompatibleWebhookQuery> {
        self.request(Method::POST, "/webhooks/{webhook_id}/{webhook_token}/github", &[&webhook_id, &webhook_token])
            .body(body)
            .empty()
    }

    /// Get original webhook message.
    ///
    /// `GET /webhooks/{webhook_id}/{webhook_token}/messages/@original`
    ///
    /// Optional parameters: [`GetOriginalWebhookMessageQuery`], passed with [`Request::query`].
    pub fn get_original_webhook_message(
        &self,
        webhook_id: WebhookId,
        webhook_token: &str,
    ) -> Request<Message, GetOriginalWebhookMessageQuery> {
        self.request(
            Method::GET,
            "/webhooks/{webhook_id}/{webhook_token}/messages/@original",
            &[&webhook_id, &webhook_token],
        )
        .json()
    }

    /// Delete original webhook message.
    ///
    /// `DELETE /webhooks/{webhook_id}/{webhook_token}/messages/@original`
    ///
    /// Optional parameters: [`DeleteOriginalWebhookMessageQuery`], passed with [`Request::query`].
    pub fn delete_original_webhook_message(
        &self,
        webhook_id: WebhookId,
        webhook_token: &str,
    ) -> Request<(), DeleteOriginalWebhookMessageQuery> {
        self.request(
            Method::DELETE,
            "/webhooks/{webhook_id}/{webhook_token}/messages/@original",
            &[&webhook_id, &webhook_token],
        )
        .empty()
    }

    /// Update original webhook message.
    ///
    /// `PATCH /webhooks/{webhook_id}/{webhook_token}/messages/@original`
    ///
    /// Optional parameters: [`UpdateOriginalWebhookMessageQuery`], passed with [`Request::query`].
    pub fn update_original_webhook_message(
        &self,
        webhook_id: WebhookId,
        webhook_token: &str,
        body: impl Into<EditMessage>,
    ) -> Request<Message, UpdateOriginalWebhookMessageQuery> {
        self.request(
            Method::PATCH,
            "/webhooks/{webhook_id}/{webhook_token}/messages/@original",
            &[&webhook_id, &webhook_token],
        )
        .message(body.into())
        .json()
    }

    /// Get webhook message.
    ///
    /// `GET /webhooks/{webhook_id}/{webhook_token}/messages/{message_id}`
    ///
    /// Optional parameters: [`GetWebhookMessageQuery`], passed with [`Request::query`].
    pub fn get_webhook_message(
        &self,
        webhook_id: WebhookId,
        webhook_token: &str,
        message_id: MessageId,
    ) -> Request<Message, GetWebhookMessageQuery> {
        self.request(
            Method::GET,
            "/webhooks/{webhook_id}/{webhook_token}/messages/{message_id}",
            &[&webhook_id, &webhook_token, &message_id],
        )
        .json()
    }

    /// Delete webhook message.
    ///
    /// `DELETE /webhooks/{webhook_id}/{webhook_token}/messages/{message_id}`
    ///
    /// Optional parameters: [`DeleteWebhookMessageQuery`], passed with [`Request::query`].
    pub fn delete_webhook_message(
        &self,
        webhook_id: WebhookId,
        webhook_token: &str,
        message_id: MessageId,
    ) -> Request<(), DeleteWebhookMessageQuery> {
        self.request(
            Method::DELETE,
            "/webhooks/{webhook_id}/{webhook_token}/messages/{message_id}",
            &[&webhook_id, &webhook_token, &message_id],
        )
        .empty()
    }

    /// Update webhook message.
    ///
    /// `PATCH /webhooks/{webhook_id}/{webhook_token}/messages/{message_id}`
    ///
    /// Optional parameters: [`UpdateWebhookMessageQuery`], passed with [`Request::query`].
    pub fn update_webhook_message(
        &self,
        webhook_id: WebhookId,
        webhook_token: &str,
        message_id: MessageId,
        body: impl Into<EditMessage>,
    ) -> Request<Message, UpdateWebhookMessageQuery> {
        self.request(
            Method::PATCH,
            "/webhooks/{webhook_id}/{webhook_token}/messages/{message_id}",
            &[&webhook_id, &webhook_token, &message_id],
        )
        .message(body.into())
        .json()
    }

    /// Execute slack compatible webhook.
    ///
    /// `POST /webhooks/{webhook_id}/{webhook_token}/slack`
    ///
    /// Optional parameters: [`ExecuteSlackCompatibleWebhookQuery`], passed with [`Request::query`].
    pub fn execute_slack_compatible_webhook(
        &self,
        webhook_id: WebhookId,
        webhook_token: &str,
        body: &serde_json::Value,
    ) -> Request<(), ExecuteSlackCompatibleWebhookQuery> {
        self.request(Method::POST, "/webhooks/{webhook_id}/{webhook_token}/slack", &[&webhook_id, &webhook_token])
            .body(body)
            .empty()
    }
}
