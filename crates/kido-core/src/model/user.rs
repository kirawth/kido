use super::{Member, User};

impl User {
    /// The name Discord shows: the display name if set, otherwise the username.
    pub fn display_name(&self) -> &str {
        self.global_name.as_deref().unwrap_or(&self.username)
    }

    /// Text that mentions the user in a message.
    pub fn mention(&self) -> String {
        self.id.mention()
    }
}

impl Member {
    /// The name Discord shows in this guild: nickname, display name or username.
    ///
    /// Empty when there is neither a nickname nor a user object.
    pub fn display_name(&self) -> &str {
        self.nick.as_deref().or(self.user.as_ref().map(User::display_name)).unwrap_or_default()
    }
}
