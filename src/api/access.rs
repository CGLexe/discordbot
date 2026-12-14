//! Authorization of remote sessions against guilds and roles (milestone R3).
//!
//! The owner token bypasses these checks. A session may only touch its own
//! user data and the guilds where Discord's member cache says it belongs,
//! with the same DJ and manager gates as the slash commands.

use axum::http::StatusCode;
use axum::response::Response;
use serenity::model::id::{GuildId, UserId};

use super::events::parse_guild_filter;
use super::problem;
use super::sessions::SessionInfo;
use super::ApiState;

/// What a request touches, for a session principal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionScope {
    /// Nothing guild- or user-specific (status, auth, radio catalog).
    Open,
    /// A guild whose player the session wants to read or control.
    Guild(u64),
    /// A guild whose settings the session wants to read or change.
    Settings(u64),
    /// A user id the session must own.
    User(u64),
    /// Every guild the events socket will listen to.
    Events(Vec<u64>),
}

/// Classify a request path (and query) for session authorization.
///
/// Unparsable ids keep their numeric slot as zero, which never matches a real
/// guild or user and is therefore denied by the membership checks.
#[must_use]
pub fn scope_of(path: &str, query: Option<&str>) -> SessionScope {
    let segments: Vec<&str> = path
        .split('/')
        .filter(|segment| !segment.is_empty())
        .collect();
    match segments.as_slice() {
        ["api", "v1", "guilds", id, rest @ ..] => match id.parse::<u64>() {
            Ok(guild) if rest.last() == Some(&"settings") => SessionScope::Settings(guild),
            Ok(guild) => SessionScope::Guild(guild),
            Err(_) => SessionScope::Guild(0),
        },
        ["api", "v1", "users", id, ..] => SessionScope::User(id.parse().unwrap_or(0)),
        ["api", "v1", "events"] => {
            SessionScope::Events(parse_guild_filter(query).unwrap_or_default())
        }
        _ => SessionScope::Open,
    }
}

/// Authorize a session principal, returning the problem response when denied.
///
/// # Errors
///
/// Returns the problem response when the session does not own the user, is
/// not a member of the guild, or fails the DJ or manager gate.
pub fn authorize(
    state: &ApiState,
    info: SessionInfo,
    scope: &SessionScope,
) -> Result<(), Box<Response>> {
    match scope {
        SessionScope::Open => Ok(()),
        SessionScope::User(user) if *user == info.user_id => Ok(()),
        SessionScope::User(_) => Err(forbidden()),
        SessionScope::Guild(guild) => check_guild(state, *guild, info.user_id, false),
        SessionScope::Settings(guild) => check_guild(state, *guild, info.user_id, true),
        SessionScope::Events(guilds) => {
            if guilds.is_empty() {
                // Listening to every guild would leak the whole bot.
                return Err(forbidden());
            }
            for guild in guilds {
                check_guild(state, *guild, info.user_id, false)?;
            }
            Ok(())
        }
    }
}

/// Whether the bot's cache knows `user` as a member of `guild`.
#[must_use]
pub fn is_member(state: &ApiState, guild_id: u64, user_id: u64) -> bool {
    state.guilds.runtime().is_some_and(|handles| {
        handles
            .cache
            .guild(GuildId::new(guild_id))
            .is_some_and(|guild| guild.members.contains_key(&UserId::new(user_id)))
    })
}

/// Enforce membership plus the DJ or manager gate for one guild.
fn check_guild(
    state: &ApiState,
    guild_id: u64,
    user_id: u64,
    manager: bool,
) -> Result<(), Box<Response>> {
    let Some(handles) = state.guilds.runtime() else {
        return Err(Box::new(problem(
            StatusCode::SERVICE_UNAVAILABLE,
            "bot_not_ready",
            "The bot is not connected yet.",
        )));
    };
    let Some(guild) = handles.cache.guild(GuildId::new(guild_id)) else {
        return Err(forbidden());
    };
    let Some(member) = guild.members.get(&UserId::new(user_id)) else {
        return Err(forbidden());
    };
    let allowed = if manager {
        crate::dj::is_manager(&guild, member)
    } else {
        crate::dj::is_dj(&guild, member, state.settings.get(guild_id).dj_role)
    };
    if allowed {
        Ok(())
    } else {
        Err(forbidden())
    }
}

#[allow(clippy::unnecessary_box_returns)] // boxed to keep the Err variant small
fn forbidden() -> Box<Response> {
    Box::new(problem(
        StatusCode::FORBIDDEN,
        "forbidden",
        "This user may not access that resource.",
    ))
}

#[cfg(test)]
mod tests {
    use super::{scope_of, SessionScope};

    #[test]
    fn classifies_guild_routes() {
        assert_eq!(
            scope_of("/api/v1/guilds/5/player", None),
            SessionScope::Guild(5)
        );
        assert_eq!(
            scope_of("/api/v1/guilds/5/queue/1/jump", None),
            SessionScope::Guild(5)
        );
        assert_eq!(
            scope_of("/api/v1/guilds/5/settings", None),
            SessionScope::Settings(5)
        );
        assert_eq!(
            scope_of("/api/v1/users/9/playlists/mix", None),
            SessionScope::User(9)
        );
        assert_eq!(
            scope_of("/api/v1/users/9/stats", None),
            SessionScope::User(9)
        );
        assert_eq!(
            scope_of("/api/v1/events", Some("guild=1&guild=2")),
            SessionScope::Events(vec![1, 2])
        );
        assert_eq!(
            scope_of("/api/v1/events", None),
            SessionScope::Events(vec![])
        );
        assert_eq!(scope_of("/api/v1/status", None), SessionScope::Open);
        assert_eq!(scope_of("/api/v1/auth/me", None), SessionScope::Open);
    }

    #[test]
    fn malformed_ids_are_classified_as_zero() {
        assert_eq!(
            scope_of("/api/v1/guilds/not-a-number/player", None),
            SessionScope::Guild(0)
        );
        assert_eq!(
            scope_of("/api/v1/users/x/playlists", None),
            SessionScope::User(0)
        );
        assert_eq!(
            scope_of("/api/v1/events", Some("guild=bad")),
            SessionScope::Events(vec![])
        );
    }
}
