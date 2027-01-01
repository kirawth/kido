use super::{GuildId, OverwriteKind, PermissionOverwrite, Permissions, RoleId, UserId};

impl Permissions {
    /// A member's permissions in a guild, before channel overwrites.
    ///
    /// `roles` are the permissions of the member's roles, including `@everyone`. The guild's owner
    /// can do everything, so check for the owner first.
    pub fn in_guild(roles: impl IntoIterator<Item = Self>) -> Self {
        let total = roles.into_iter().fold(Self::empty(), Self::union);
        if total.contains(Self::ADMINISTRATOR) { Self::from_bits_retain(!0) } else { total }
    }

    /// The names as users know them, such as `ban members, kick members`.
    pub fn names(self) -> String {
        let names: Vec<_> = self.iter_names().map(|(name, _)| name.replace('_', " ").to_lowercase()).collect();
        names.join(", ")
    }

    /// Which of these permissions are not here. Administrators have all of them.
    #[must_use]
    pub fn missing(self, needed: Self) -> Self {
        if self.contains(Self::ADMINISTRATOR) { Self::empty() } else { needed - self }
    }

    /// Applies a channel's overwrites to a member's guild permissions, in the order Discord does.
    #[must_use]
    pub fn in_channel(
        self,
        guild: GuildId,
        user: UserId,
        roles: &[RoleId],
        overwrites: &[PermissionOverwrite],
    ) -> Self {
        if self.contains(Self::ADMINISTRATOR) {
            return self;
        }
        let find =
            |kind: OverwriteKind, id: u64| overwrites.iter().find(|entry| entry.kind == kind && entry.id.get() == id);
        let apply = |total: Self, overwrite: Option<&PermissionOverwrite>| {
            overwrite.map_or(total, |entry| (total - entry.deny) | entry.allow)
        };

        let everyone = apply(self, find(OverwriteKind::Role, guild.get()));
        let (allow, deny) = roles
            .iter()
            .filter_map(|role| find(OverwriteKind::Role, role.get()))
            .fold((Self::empty(), Self::empty()), |(allow, deny), entry| (allow | entry.allow, deny | entry.deny));
        apply((everyone - deny) | allow, find(OverwriteKind::Member, user.get()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn overwrite(id: u64, kind: OverwriteKind, allow: Permissions, deny: Permissions) -> PermissionOverwrite {
        PermissionOverwrite { id: id.into(), kind, allow, deny }
    }

    #[test]
    fn overwrites_apply_everyone_then_roles_then_member() {
        let (view, send) = (Permissions::VIEW_CHANNEL, Permissions::SEND_MESSAGES);
        let none = Permissions::empty();
        let overwrites = [
            overwrite(1, OverwriteKind::Role, none, view | send),
            overwrite(2, OverwriteKind::Role, view, none),
            overwrite(3, OverwriteKind::Role, none, view),
            overwrite(9, OverwriteKind::Member, send, none),
        ];
        let resolve =
            |user, roles: &[RoleId]| (view | send).in_channel(1.into(), UserId::new(user), roles, &overwrites);
        assert_eq!(resolve(8, &[]), none);
        // An allow on any role beats a deny on another.
        assert_eq!(resolve(8, &[2.into(), 3.into()]), view);
        assert_eq!(resolve(9, &[2.into()]), view | send);
    }

    #[test]
    fn administrators_ignore_overwrites() {
        let all = Permissions::in_guild([Permissions::ADMINISTRATOR]);
        let deny = [overwrite(1, OverwriteKind::Role, Permissions::empty(), Permissions::VIEW_CHANNEL)];
        assert!(all.in_channel(1.into(), 2.into(), &[], &deny).contains(Permissions::VIEW_CHANNEL));
    }
}
