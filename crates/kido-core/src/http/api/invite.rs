// Written by spec/generate.py. Edit spec/config.py instead of this file.

use super::*;

impl Http {
    /// Get invite.
    ///
    /// `GET /invites/{code}`
    ///
    /// Optional parameters: [`GetInviteQuery`], passed with [`Request::query`].
    pub fn get_invite(&self, code: &str) -> Request<Invite, GetInviteQuery> {
        self.request(Method::GET, "/invites/{code}", &[&code]).json()
    }

    /// Delete invite.
    ///
    /// `DELETE /invites/{code}`
    pub fn delete_invite(&self, code: &str) -> Request<Invite> {
        self.request(Method::DELETE, "/invites/{code}", &[&code]).json()
    }

    /// Get invite target users.
    ///
    /// `GET /invites/{code}/target-users`
    pub fn get_invite_target_users(&self, code: &str) -> Request<Bytes> {
        self.request(Method::GET, "/invites/{code}/target-users", &[&code]).bytes()
    }

    /// Bulk add invite target users.
    ///
    /// `POST /invites/{code}/target-users/bulk-add`
    pub fn bulk_add_invite_target_users(&self, code: &str, body: BulkAddInviteTargetUsers) -> Request<()> {
        self.request(Method::POST, "/invites/{code}/target-users/bulk-add", &[&code]).body(&body).empty()
    }

    /// Bulk delete invite target users.
    ///
    /// `POST /invites/{code}/target-users/bulk-delete`
    pub fn bulk_delete_invite_target_users(&self, code: &str, body: BulkDeleteInviteTargetUsers) -> Request<()> {
        self.request(Method::POST, "/invites/{code}/target-users/bulk-delete", &[&code]).body(&body).empty()
    }

    /// Get invite target users job status.
    ///
    /// `GET /invites/{code}/target-users/job-status`
    pub fn get_invite_target_users_job_status(&self, code: &str) -> Request<InviteTargetJob> {
        self.request(Method::GET, "/invites/{code}/target-users/job-status", &[&code]).json()
    }

    /// Add invite target user.
    ///
    /// `PUT /invites/{code}/target-users/{user_id}`
    pub fn add_invite_target_user(&self, code: &str, user_id: UserId) -> Request<()> {
        self.request(Method::PUT, "/invites/{code}/target-users/{user_id}", &[&code, &user_id]).empty()
    }

    /// Delete invite target user.
    ///
    /// `DELETE /invites/{code}/target-users/{user_id}`
    pub fn delete_invite_target_user(&self, code: &str, user_id: UserId) -> Request<()> {
        self.request(Method::DELETE, "/invites/{code}/target-users/{user_id}", &[&code, &user_id]).empty()
    }
}
