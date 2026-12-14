//! Discord OAuth login for remote Studio sessions (milestone R2).
//!
//! Studio opens the Discord authorize page and sends the returned `code` to
//! `POST /api/v1/auth/discord`; the API exchanges it for the user id and issues
//! its own opaque session token. Every later request may use that token instead
//! of the owner token. The exchange is a trait so tests never call Discord.

use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use axum::extract::rejection::JsonRejection;
use axum::extract::{FromRequestParts, State};
use axum::http::request::Parts;
use axum::http::{header, HeaderMap};
use axum::Json;
use serde::{Deserialize, Serialize};

use super::control::ApiError;
use super::sessions::{SessionInfo, SESSION_TTL_SECS};
use super::ApiState;

/// Discord token endpoint used to exchange the authorization code.
const DISCORD_TOKEN_URL: &str = "https://discord.com/api/oauth2/token";
/// Bound for opening a connection to Discord.
const DISCORD_CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// Bound for one complete Discord request.
const DISCORD_REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
/// Discord endpoint that returns the authenticated user.
const DISCORD_ME_URL: &str = "https://discord.com/api/users/@me";

/// Who made the request; inserted into the request extensions by the bearer
/// middleware.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Principal {
    /// The static owner token.
    Owner,
    /// A Discord user with a remote session.
    Session(SessionInfo),
}

impl Principal {
    /// Discord user id of a session principal; the owner has no user id.
    #[must_use]
    pub fn user_id(self) -> Option<u64> {
        match self {
            Self::Owner => None,
            Self::Session(info) => Some(info.user_id),
        }
    }
}

impl<S: Send + Sync> FromRequestParts<S> for Principal {
    type Rejection = ApiError;

    // No await is needed, so return a ready future instead of an async block.
    fn from_request_parts(
        parts: &mut Parts,
        _state: &S,
    ) -> impl Future<Output = Result<Self, Self::Rejection>> + Send {
        std::future::ready(
            parts
                .extensions
                .get::<Principal>()
                .cloned()
                .ok_or(ApiError::Unauthorized),
        )
    }
}

/// The Discord user behind an authorization code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscordUser {
    pub id: u64,
    pub username: Option<String>,
    pub global_name: Option<String>,
}

/// Boxed future returned by [`DiscordOAuth::exchange`].
pub type OAuthFuture<'a> = Pin<Box<dyn Future<Output = Result<DiscordUser, ApiError>> + Send + 'a>>;

/// Discord side of the login, stubbed in tests.
pub trait DiscordOAuth: Send + Sync {
    /// Exchange an authorization code for the Discord user.
    fn exchange(&self, code: &str, redirect_uri: &str) -> OAuthFuture<'_>;
}

/// Production client over the Discord HTTP API.
pub struct DiscordHttp {
    client: reqwest::Client,
    client_id: String,
    client_secret: String,
}

impl DiscordHttp {
    /// Build the client from the OAuth app credentials.
    #[must_use]
    pub fn new(client_id: &str, client_secret: &str) -> Self {
        let client = reqwest::Client::builder()
            .connect_timeout(DISCORD_CONNECT_TIMEOUT)
            .timeout(DISCORD_REQUEST_TIMEOUT)
            .build()
            .unwrap_or_else(|error| {
                tracing::warn!(%error, "failed to build the Discord client; using defaults");
                reqwest::Client::new()
            });
        Self {
            client,
            client_id: client_id.to_owned(),
            client_secret: client_secret.to_owned(),
        }
    }
}

impl DiscordOAuth for DiscordHttp {
    fn exchange(&self, code: &str, redirect_uri: &str) -> OAuthFuture<'_> {
        let code = code.to_owned();
        let redirect_uri = redirect_uri.to_owned();
        Box::pin(async move {
            let form = [
                ("client_id", self.client_id.as_str()),
                ("client_secret", self.client_secret.as_str()),
                ("grant_type", "authorization_code"),
                ("code", code.as_str()),
                ("redirect_uri", redirect_uri.as_str()),
            ];
            let response = self
                .client
                .post(DISCORD_TOKEN_URL)
                .form(&form)
                .send()
                .await
                .map_err(|_| ApiError::DiscordUnavailable)?;
            if !response.status().is_success() {
                return Err(ApiError::OAuthRejected);
            }
            let token: TokenResponse = response
                .json()
                .await
                .map_err(|_| ApiError::DiscordUnavailable)?;
            let response = self
                .client
                .get(DISCORD_ME_URL)
                .bearer_auth(&token.access_token)
                .send()
                .await
                .map_err(|_| ApiError::DiscordUnavailable)?;
            if !response.status().is_success() {
                return Err(ApiError::OAuthRejected);
            }
            let user: UserResponse = response
                .json()
                .await
                .map_err(|_| ApiError::DiscordUnavailable)?;
            discord_user(user)
        })
    }
}

#[derive(Debug, Deserialize)]
struct TokenResponse {
    access_token: String,
}

#[derive(Debug, Deserialize)]
struct UserResponse {
    id: String,
    #[serde(default)]
    username: Option<String>,
    #[serde(default)]
    global_name: Option<String>,
}

/// Map the `/users/@me` payload to a [`DiscordUser`].
fn discord_user(user: UserResponse) -> Result<DiscordUser, ApiError> {
    Ok(DiscordUser {
        id: user
            .id
            .parse::<u64>()
            .map_err(|_| ApiError::DiscordUnavailable)?,
        username: user.username,
        global_name: user.global_name,
    })
}

/// Body of `POST /api/v1/auth/discord`.
#[derive(Debug, Deserialize)]
pub struct DiscordLoginRequest {
    pub code: String,
    pub redirect_uri: String,
}

/// A freshly issued session. The token is returned only once.
#[derive(Debug, Serialize)]
pub struct SessionResponse {
    pub token: String,
    pub user_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub global_name: Option<String>,
    pub expires_at: u64,
}

/// Body of `POST /api/v1/auth/revoke`.
#[derive(Debug, Deserialize)]
pub struct RevokeRequest {
    pub user_id: String,
}

/// Result of revoking a user's sessions.
#[derive(Debug, Serialize)]
pub struct RevokedResponse {
    pub revoked: usize,
}

/// What the caller is, for Studio's header.
#[derive(Debug, Serialize)]
pub struct MeResponse {
    pub owner: bool,
    pub user_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub global_name: Option<String>,
    pub expires_at: Option<u64>,
}

/// Result of logging out.
#[derive(Debug, Serialize)]
pub struct LogoutResponse {
    pub revoked: bool,
}

/// Exchange a Discord authorization code for a session token.
///
/// # Errors
///
/// Returns `503` when OAuth is not configured, `502`-family codes when
/// Discord rejects the exchange, and `500` when the session cannot be stored.
pub async fn discord_login(
    State(state): State<ApiState>,
    request: Result<Json<DiscordLoginRequest>, JsonRejection>,
) -> Result<Json<SessionResponse>, ApiError> {
    let Json(request) = request.map_err(|_| ApiError::InvalidSetting)?;
    let Some(oauth) = state.oauth.as_ref() else {
        super::audit("discord_login", "disabled");
        return Err(ApiError::OAuthDisabled);
    };
    let code = request.code.trim();
    if code.is_empty() {
        return Err(ApiError::OAuthRejected);
    }
    let user = match oauth.exchange(code, request.redirect_uri.trim()).await {
        Ok(user) => user,
        Err(error) => {
            super::audit("discord_login", "rejected");
            return Err(error);
        }
    };
    let (token, info) = state
        .sessions
        .create_with_identity(user.id, user.username, user.global_name, SESSION_TTL_SECS)
        .map_err(|_| {
            super::audit("discord_login", "storage_error");
            ApiError::Storage
        })?;
    super::audit("discord_login", "ok");
    Ok(Json(SessionResponse {
        token,
        user_id: info.user_id.to_string(),
        username: info.username,
        global_name: info.global_name,
        expires_at: info.expires_at,
    }))
}

pub async fn me(principal: Principal) -> Json<MeResponse> {
    match principal {
        Principal::Owner => Json(MeResponse {
            owner: true,
            user_id: None,
            username: None,
            global_name: None,
            expires_at: None,
        }),
        Principal::Session(info) => Json(MeResponse {
            owner: false,
            user_id: Some(info.user_id.to_string()),
            username: info.username,
            global_name: info.global_name,
            expires_at: Some(info.expires_at),
        }),
    }
}

/// Revoke the calling session (the owner token has nothing to revoke).
///
/// # Errors
///
/// Returns `401` without a bearer token and `500` when the sessions file
/// cannot be written.
pub async fn logout(
    State(state): State<ApiState>,
    principal: Principal,
    headers: HeaderMap,
) -> Result<Json<LogoutResponse>, ApiError> {
    let revoked = match principal {
        Principal::Owner => false,
        Principal::Session(_) => {
            let token = bearer(&headers).ok_or(ApiError::Unauthorized)?;
            state
                .sessions
                .revoke(token)
                .map_err(|_| ApiError::Storage)?
        }
    };
    super::audit("logout", if revoked { "revoked" } else { "owner" });
    Ok(Json(LogoutResponse { revoked }))
}

/// Revoke every session of one user (owner only).
///
/// # Errors
///
/// Returns `403` for a session principal, `422` for a bad user id and `500`
/// when the sessions file cannot be written.
pub async fn revoke_user(
    State(state): State<ApiState>,
    principal: Principal,
    request: Result<Json<RevokeRequest>, JsonRejection>,
) -> Result<Json<RevokedResponse>, ApiError> {
    if principal != Principal::Owner {
        return Err(ApiError::Forbidden);
    }
    let Json(request) = request.map_err(|_| ApiError::InvalidSetting)?;
    let user_id = request
        .user_id
        .trim()
        .parse::<u64>()
        .map_err(|_| ApiError::InvalidUser)?;
    let revoked = state
        .sessions
        .revoke_user(user_id)
        .map_err(|_| ApiError::Storage)?;
    super::audit("revoke_user", "ok");
    Ok(Json(RevokedResponse { revoked }))
}

/// Bearer token of a request header, shared with the middleware.
pub(crate) fn bearer(headers: &HeaderMap) -> Option<&str> {
    let value = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let (scheme, token) = value.split_once(' ')?;
    if !scheme.eq_ignore_ascii_case("bearer") {
        return None;
    }
    let token = token.trim();
    (!token.is_empty()).then_some(token)
}

#[cfg(test)]
mod tests {
    use super::{discord_user, UserResponse};

    #[test]
    fn maps_the_discord_user_identity() {
        let user: UserResponse =
            serde_json::from_str(r#"{"id":"42","username":"foo","global_name":"Foo Bar"}"#)
                .expect("user payload");
        let mapped = discord_user(user).expect("discord user");
        assert_eq!(mapped.id, 42);
        assert_eq!(mapped.username.as_deref(), Some("foo"));
        assert_eq!(mapped.global_name.as_deref(), Some("Foo Bar"));
    }

    #[test]
    fn user_payloads_without_identity_still_map() {
        let user: UserResponse = serde_json::from_str(r#"{"id":"42"}"#).expect("legacy payload");
        let mapped = discord_user(user).expect("discord user");
        assert_eq!(mapped.id, 42);
        assert_eq!(mapped.username, None);
        assert_eq!(mapped.global_name, None);
    }

    #[test]
    fn user_payloads_with_an_invalid_id_are_rejected() {
        let user: UserResponse = serde_json::from_str(r#"{"id":"nope"}"#).expect("payload");
        assert!(discord_user(user).is_err());
    }
}
