//! DJ-role and guild-manager permission checks.

use serenity::model::guild::{Guild, Member};
use serenity::model::id::RoleId;
use serenity::model::Permissions;

/// Effective guild permissions from a member's roles plus @everyone.
fn member_permissions(guild: &Guild, member: &Member) -> Permissions {
    let mut permissions = member
        .roles
        .iter()
        .filter_map(|role_id| guild.roles.get(role_id))
        .fold(Permissions::empty(), |acc, role| acc | role.permissions);
    if let Some(everyone) = guild.roles.get(&RoleId::new(guild.id.get())) {
        permissions |= everyone.permissions;
    }
    permissions
}

/// Pure DJ gate used by [`is_dj`].
fn allowed(dj_role: Option<u64>, is_owner: bool, has_role: bool, is_admin: bool) -> bool {
    match dj_role {
        None => true,
        Some(_) => is_owner || has_role || is_admin,
    }
}

/// Pure manager gate used by [`is_manager`].
fn manager_allowed(is_owner: bool, can_manage: bool, is_admin: bool) -> bool {
    is_owner || can_manage || is_admin
}

/// Return `true` when `member` may run a DJ-protected command in `guild`.
///
/// With no DJ role configured everyone is allowed. Guild owners, members with
/// the DJ role and administrators bypass the gate. The member must come from
/// the interaction payload, never from an optional cache entry: without the
/// privileged members intent the cache is not authoritative.
pub fn is_dj(guild: &Guild, member: &Member, dj_role: Option<u64>) -> bool {
    let Some(role_id) = dj_role else {
        return true;
    };
    let permissions = member_permissions(guild, member);
    allowed(
        Some(role_id),
        guild.owner_id == member.user.id,
        member.roles.contains(&RoleId::new(role_id)),
        permissions.administrator(),
    )
}

/// Return `true` when `member` may change guild settings.
pub fn is_manager(guild: &Guild, member: &Member) -> bool {
    let permissions = member_permissions(guild, member);
    manager_allowed(
        guild.owner_id == member.user.id,
        permissions.manage_guild(),
        permissions.administrator(),
    )
}

#[cfg(test)]
mod tests {
    use super::{allowed, manager_allowed};

    #[test]
    fn dj_gate_allows_owners_roles_and_admins() {
        assert!(allowed(None, false, false, false));
        assert!(allowed(Some(1), true, false, false));
        assert!(allowed(Some(1), false, true, false));
        assert!(allowed(Some(1), false, false, true));
        assert!(!allowed(Some(1), false, false, false));
    }

    #[test]
    fn manager_gate_allows_owners_managers_and_admins() {
        assert!(manager_allowed(true, false, false));
        assert!(manager_allowed(false, true, false));
        assert!(manager_allowed(false, false, true));
        assert!(!manager_allowed(false, false, false));
    }
}
