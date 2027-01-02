use std::ops::Deref;

use serde::{Deserialize, Serialize};

use super::{Application, Member, MembershipState, TeamMember, TeamRole, User, UserId};

/// Someone a message mentions. It dereferences to the [`User`].
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct MentionedUser {
    /// The user.
    #[serde(flatten)]
    pub user: User,
    /// Their member data, without the user. Only set on gateway events, for members of the guild.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub member: Option<Box<Member>>,
}

impl Deref for MentionedUser {
    type Target = User;

    fn deref(&self) -> &User {
        &self.user
    }
}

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
        self.nick.as_deref().or(self.user.as_deref().map(User::display_name)).unwrap_or_default()
    }
}

impl Application {
    /// Who may change the application: its owner, or its team without invited and read-only members.
    pub fn owners(&self) -> Vec<UserId> {
        let Some(team) = &self.team else { return self.owner.iter().map(|owner| owner.id).collect() };
        let may_change = |member: &&TeamMember| {
            member.membership_state == MembershipState::Accepted
                && matches!(member.role, TeamRole::Admin | TeamRole::Developer)
        };
        let others = team.members.iter().filter(may_change).map(|member| member.user.id);
        std::iter::once(team.owner_user_id).chain(others.filter(|&id| id != team.owner_user_id)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mentioned_users_keep_their_member_data() {
        let json = serde_json::json!({
            "id": "8", "username": "mia", "public_flags": 64, "avatar": null, "new": [1],
            "member": { "roles": ["5"], "nick": "Mia", "flags": 2 },
        });
        let mentioned: MentionedUser = serde_json::from_value(json).unwrap();
        assert_eq!((mentioned.id, mentioned.username.as_str()), (UserId::new(8), "mia"));
        assert_eq!(mentioned.member.as_ref().unwrap().nick.as_deref(), Some("Mia"));
        let text = serde_json::to_string(&mentioned).unwrap();
        assert_eq!(serde_json::from_str::<MentionedUser>(&text).unwrap(), mentioned);
    }

    #[test]
    fn owners_are_those_who_may_change_the_application() {
        let member = |id: &str, state: u8, role: &str| {
            serde_json::json!({
                "user": { "id": id, "username": "a" }, "team_id": "1", "membership_state": state, "role": role,
            })
        };
        let team = serde_json::json!({
            "id": "1", "name": "team", "owner_user_id": "10",
            "members": [
                member("10", 2, "admin"), member("11", 2, "developer"), member("12", 2, "read_only"),
                member("13", 1, "admin"), member("14", 2, "new role"),
            ],
        });
        let application = |value| serde_json::from_value::<Application>(value).unwrap();
        // With a team, Discord sends a made-up user as the owner.
        let owned_by_team = serde_json::json!({ "id": "1", "owner": { "id": "1", "username": "team" }, "team": team });
        assert_eq!(application(owned_by_team).owners(), [UserId::new(10), UserId::new(11)]);
        let owned = serde_json::json!({ "id": "1", "owner": { "id": "7", "username": "mia" }, "team": null });
        assert_eq!(application(owned).owners(), [UserId::new(7)]);
        assert!(application(serde_json::json!({ "id": "1" })).owners().is_empty());
    }
}
