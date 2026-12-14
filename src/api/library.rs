//! REST handlers for settings, history and saved playlists (milestone M2).
//!
//! The handlers reuse the same stores as the slash commands: `SettingsStore`
//! for per-guild preferences, the bounded history kept by `GuildState` and
//! `PlaylistsStore` for per-user playlists. Queue snapshots come from
//! [`super::control::PlayerControl`], so the API never talks to Lavalink
//! directly.

use axum::extract::rejection::JsonRejection;
use axum::extract::{FromRequestParts, Path, State};
use axum::http::request::Parts;
use axum::http::StatusCode;
use axum::Json;
use serde::{Deserialize, Serialize};

use super::control::{ApiError, QueueEntryDto};
use super::routes::GuildPath;
use super::ApiState;
use crate::i18n::Locale;
use crate::playback::ops::{MAX_VOLUME, MIN_VOLUME};
use crate::playlists::{normalize_name, PlaylistError, SaveError, SavedTrack};
use crate::settings::{GuildSettings, SettingsStore};
use crate::state::LoopMode;

/// Volume used when a guild has never saved one.
pub const DEFAULT_VOLUME: u16 = 100;

/// Persisted settings of one guild with defaults resolved.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SettingsDto {
    pub dj_role: Option<String>,
    pub volume: u16,
    pub loop_mode: String,
    pub mode_247: bool,
    pub autoplay: bool,
    pub locale: Option<String>,
}

impl SettingsDto {
    /// Resolve stored options into the shape the app consumes.
    #[must_use]
    pub fn from_guild(settings: &GuildSettings) -> Self {
        Self {
            dj_role: settings.dj_role.map(|role| role.to_string()),
            volume: settings.volume.unwrap_or(DEFAULT_VOLUME),
            loop_mode: settings
                .loop_mode
                .clone()
                .unwrap_or_else(|| LoopMode::Off.as_str().to_owned()),
            mode_247: settings.mode_247.unwrap_or(false),
            autoplay: settings.autoplay.unwrap_or(false),
            locale: settings.locale.clone(),
        }
    }
}

/// Body of `PUT /guilds/{id}/settings`; absent fields keep their value.
///
/// `dj_role` and `locale` accept `null` to clear the stored value.
#[derive(Debug, Default, Deserialize)]
pub struct SettingsUpdate {
    #[serde(default, deserialize_with = "deserialize_some")]
    pub dj_role: Option<serde_json::Value>,
    #[serde(default)]
    pub volume: Option<u16>,
    #[serde(default)]
    pub loop_mode: Option<String>,
    #[serde(default)]
    pub mode_247: Option<bool>,
    #[serde(default)]
    pub autoplay: Option<bool>,
    #[serde(default, deserialize_with = "deserialize_some")]
    pub locale: Option<serde_json::Value>,
}

/// Keep an explicit `null` as `Some(Value::Null)` instead of collapsing it
/// into the same `None` as an absent field.
fn deserialize_some<'de, T, D>(deserializer: D) -> Result<Option<T>, D::Error>
where
    T: Deserialize<'de>,
    D: serde::Deserializer<'de>,
{
    T::deserialize(deserializer).map(Some)
}

/// A patchable field: absent, explicitly `null`, or a value.
#[derive(Debug, Default, PartialEq, Eq)]
enum Nullable<T> {
    #[default]
    Missing,
    Null,
    Value(T),
}

/// Validated changes from a [`SettingsUpdate`].
#[derive(Debug, Default, PartialEq, Eq)]
struct SettingsChange {
    dj_role: Nullable<u64>,
    volume: Option<u16>,
    loop_mode: Option<String>,
    mode_247: Option<bool>,
    autoplay: Option<bool>,
    locale: Nullable<String>,
}

impl SettingsUpdate {
    /// Validate every field before any of them is persisted, so a rejected
    /// value never leaves a partial change behind.
    fn validate(self) -> Result<SettingsChange, ApiError> {
        let dj_role = match self.dj_role {
            None => Nullable::Missing,
            Some(serde_json::Value::Null) => Nullable::Null,
            Some(serde_json::Value::String(raw)) if raw.trim().is_empty() => Nullable::Null,
            Some(serde_json::Value::String(raw)) => Nullable::Value(
                raw.trim()
                    .parse::<u64>()
                    .map_err(|_| ApiError::InvalidDjRole)?,
            ),
            Some(_) => return Err(ApiError::InvalidDjRole),
        };
        let locale = match self.locale {
            None => Nullable::Missing,
            Some(serde_json::Value::Null) => Nullable::Null,
            Some(serde_json::Value::String(raw)) => Nullable::Value(
                Locale::parse(&raw)
                    .ok_or(ApiError::InvalidLocale)?
                    .code()
                    .to_owned(),
            ),
            Some(_) => return Err(ApiError::InvalidLocale),
        };
        let loop_mode = match self.loop_mode.as_deref() {
            None => None,
            Some(raw) => Some(
                LoopMode::parse(raw)
                    .ok_or(ApiError::InvalidLoopMode)?
                    .as_str()
                    .to_owned(),
            ),
        };
        if let Some(volume) = self.volume {
            if !(MIN_VOLUME..=MAX_VOLUME).contains(&volume) {
                return Err(ApiError::InvalidVolume);
            }
        }
        Ok(SettingsChange {
            dj_role,
            volume: self.volume,
            loop_mode,
            mode_247: self.mode_247,
            autoplay: self.autoplay,
            locale,
        })
    }
}

/// Apply validated changes to the store, writing playback preferences once.
fn apply_settings(
    store: &SettingsStore,
    guild_id: u64,
    change: SettingsChange,
) -> Result<SettingsDto, ApiError> {
    let current = store.get(guild_id);
    match change.dj_role {
        Nullable::Missing => {}
        Nullable::Null => {
            store
                .set_dj_role(guild_id, None)
                .map_err(|_| ApiError::Storage)?;
        }
        Nullable::Value(role) => {
            store
                .set_dj_role(guild_id, Some(role))
                .map_err(|_| ApiError::Storage)?;
        }
    }
    match change.locale {
        Nullable::Missing => {}
        Nullable::Null => {
            store
                .set_locale(guild_id, None)
                .map_err(|_| ApiError::Storage)?;
        }
        Nullable::Value(locale) => {
            store
                .set_locale(guild_id, Some(&locale))
                .map_err(|_| ApiError::Storage)?;
        }
    }
    if change.volume.is_some()
        || change.loop_mode.is_some()
        || change.mode_247.is_some()
        || change.autoplay.is_some()
    {
        let volume = change.volume.or(current.volume).unwrap_or(DEFAULT_VOLUME);
        let loop_mode = change
            .loop_mode
            .or(current.loop_mode)
            .unwrap_or_else(|| LoopMode::Off.as_str().to_owned());
        let mode_247 = change.mode_247.or(current.mode_247).unwrap_or(false);
        let autoplay = change.autoplay.or(current.autoplay).unwrap_or(false);
        store
            .save_playback(guild_id, volume, &loop_mode, mode_247, autoplay)
            .map_err(|_| ApiError::Storage)?;
    }
    Ok(SettingsDto::from_guild(&store.get(guild_id)))
}

/// One recently started track, newest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HistoryEntryDto {
    pub index: usize,
    pub title: String,
}

/// One saved track of a playlist.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SavedTrackDto {
    pub title: String,
    pub author: String,
    pub uri: String,
}

impl From<SavedTrack> for SavedTrackDto {
    fn from(track: SavedTrack) -> Self {
        Self {
            title: track.title,
            author: track.author,
            uri: track.uri,
        }
    }
}

/// One playlist with its tracks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PlaylistDto {
    pub name: String,
    pub tracks: Vec<SavedTrackDto>,
}

/// Body of `POST /users/{id}/playlists`.
#[derive(Debug, Deserialize)]
pub struct SaveQueueRequest {
    pub name: String,
    pub guild_id: String,
}

/// Result of saving the current queue as a playlist.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SavedPlaylistDto {
    pub name: String,
    pub tracks: usize,
}

/// User id from `/users/{id}`.
pub struct UserPath(pub u64);

impl<S: Send + Sync> FromRequestParts<S> for UserPath {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let Path(raw) = Path::<String>::from_request_parts(parts, state)
            .await
            .map_err(|_| ApiError::InvalidUser)?;
        raw.parse::<u64>()
            .map(UserPath)
            .map_err(|_| ApiError::InvalidUser)
    }
}

/// User id and playlist name from `/users/{id}/playlists/{name}`.
pub struct PlaylistPath {
    pub user: u64,
    pub name: String,
}

impl<S: Send + Sync> FromRequestParts<S> for PlaylistPath {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let Path((user, name)) = Path::<(String, String)>::from_request_parts(parts, state)
            .await
            .map_err(|_| ApiError::PlaylistNotFound)?;
        let user = user.parse::<u64>().map_err(|_| ApiError::InvalidUser)?;
        Ok(PlaylistPath { user, name })
    }
}

/// Map a playlist rejection onto the API error contract.
fn playlist_error(error: PlaylistError) -> ApiError {
    match error {
        PlaylistError::EmptyName | PlaylistError::NameTooLong => ApiError::InvalidPlaylistName,
        PlaylistError::TooManyPlaylists => ApiError::TooManyPlaylists,
        PlaylistError::EmptyPlaylist => ApiError::EmptyPlaylist,
    }
}

impl From<SaveError> for ApiError {
    /// Map a save failure onto the API error contract.
    fn from(error: SaveError) -> Self {
        match error {
            SaveError::Rejected(rejected) => playlist_error(rejected),
            SaveError::Io(_) => ApiError::Storage,
        }
    }
}

/// Keep the metadata needed to resolve a queued track again.
fn saved_track(entry: QueueEntryDto) -> SavedTrack {
    let QueueEntryDto {
        title, author, uri, ..
    } = entry;
    SavedTrack { title, author, uri }
}

pub async fn settings(
    State(state): State<ApiState>,
    GuildPath(guild): GuildPath,
) -> Json<SettingsDto> {
    Json(SettingsDto::from_guild(&state.settings.get(guild)))
}

/// Change some guild settings, validating every field first.
///
/// # Errors
///
/// Returns `400` for any invalid field (nothing is written in that case) and
/// `500` when the settings file cannot be written.
pub async fn update_settings(
    State(state): State<ApiState>,
    GuildPath(guild): GuildPath,
    request: Result<Json<SettingsUpdate>, JsonRejection>,
) -> Result<Json<SettingsDto>, ApiError> {
    let Json(update) = request.map_err(|_| ApiError::InvalidSetting)?;
    let change = update.validate()?;
    let settings = apply_settings(&state.settings, guild, change)?;
    super::audit("settings_update", "ok");
    Ok(Json(settings))
}

pub async fn history(
    State(state): State<ApiState>,
    GuildPath(guild): GuildPath,
) -> Json<Vec<HistoryEntryDto>> {
    let entries = match state.guilds.existing_session(guild) {
        Some(session) => {
            let details = session.details.lock().await;
            details
                .recent_tracks
                .iter()
                .rev()
                .enumerate()
                .map(|(index, title)| HistoryEntryDto {
                    index: index + 1,
                    title: title.clone(),
                })
                .collect()
        }
        None => Vec::new(),
    };
    Json(entries)
}

pub async fn playlists(
    State(state): State<ApiState>,
    UserPath(user): UserPath,
) -> Json<Vec<String>> {
    Json(state.playlists.list(user))
}

/// One saved playlist with its tracks.
///
/// # Errors
///
/// Returns `404` when the playlist does not exist.
pub async fn playlist(
    State(state): State<ApiState>,
    PlaylistPath { user, name }: PlaylistPath,
) -> Result<Json<PlaylistDto>, ApiError> {
    match state.playlists.get(user, &name) {
        Some(playlist) => Ok(Json(PlaylistDto {
            name,
            tracks: playlist
                .tracks
                .into_iter()
                .map(SavedTrackDto::from)
                .collect(),
        })),
        None => Err(ApiError::PlaylistNotFound),
    }
}

/// Delete one saved playlist.
///
/// # Errors
///
/// Returns `404` when the playlist does not exist and `500` when the
/// playlists file cannot be written.
pub async fn delete_playlist(
    State(state): State<ApiState>,
    PlaylistPath { user, name }: PlaylistPath,
) -> Result<StatusCode, ApiError> {
    let deleted = state
        .playlists
        .delete(user, &name)
        .map_err(|_| ApiError::Storage)?;
    if !deleted {
        return Err(ApiError::PlaylistNotFound);
    }
    super::audit("playlist_delete", "ok");
    Ok(StatusCode::NO_CONTENT)
}

/// Save the current queue of `guild_id` as a playlist of `user`.
///
/// # Errors
///
/// Returns `409` when the guild has no player, `400` for a bad name or guild
/// id, `409` when the user has too many playlists and `500` on storage errors.
pub async fn save_playlist(
    State(state): State<ApiState>,
    UserPath(user): UserPath,
    request: Result<Json<SaveQueueRequest>, JsonRejection>,
) -> Result<Json<SavedPlaylistDto>, ApiError> {
    let Json(request) = request.map_err(|_| ApiError::InvalidSetting)?;
    let guild = request
        .guild_id
        .trim()
        .parse::<u64>()
        .map_err(|_| ApiError::InvalidGuild)?;
    let name = normalize_name(&request.name).map_err(playlist_error)?;
    let queued = state.control.queue(guild).await?;
    let tracks: Vec<SavedTrack> = queued.into_iter().map(saved_track).collect();
    let count = state
        .playlists
        .save(user, &name, tracks)
        .map_err(ApiError::from)?;
    super::audit("playlist_save", "ok");
    Ok(Json(SavedPlaylistDto {
        name,
        tracks: count,
    }))
}

#[cfg(test)]
mod tests {
    use super::{Nullable, SettingsDto, SettingsUpdate};
    use crate::settings::GuildSettings;

    fn update(json: &str) -> SettingsUpdate {
        serde_json::from_str(json).expect("valid update")
    }

    #[test]
    fn resolves_defaults_for_a_guild_without_settings() {
        let dto = SettingsDto::from_guild(&GuildSettings::default());
        assert_eq!(dto.volume, 100);
        assert_eq!(dto.loop_mode, "off");
        assert!(!dto.mode_247);
        assert!(!dto.autoplay);
        assert_eq!(dto.dj_role, None);
        assert_eq!(dto.locale, None);
    }

    #[test]
    fn validates_every_field() {
        assert!(update("{\"volume\":151}").validate().is_err());
        assert!(update("{\"loop_mode\":\"all\"}").validate().is_err());
        assert!(update("{\"locale\":\"fr\"}").validate().is_err());
        assert!(update("{\"dj_role\":\"abc\"}").validate().is_err());
        assert!(update("{\"dj_role\":\"123\",\"volume\":100}")
            .validate()
            .is_ok());
    }

    #[test]
    fn null_clears_dj_role_and_locale() {
        let change = update("{\"dj_role\":null,\"locale\":null}")
            .validate()
            .expect("valid");
        assert_eq!(change.dj_role, Nullable::Null);
        assert_eq!(change.locale, Nullable::Null);
    }

    #[test]
    fn blank_dj_role_clears_it_too() {
        let change = update("{\"dj_role\":\"  \"}").validate().expect("valid");
        assert_eq!(change.dj_role, Nullable::Null);
    }

    #[test]
    fn normalizes_loop_and_locale_values() {
        let change = update("{\"loop_mode\":\"QUEUE\",\"locale\":\"English\"}")
            .validate()
            .expect("valid");
        assert_eq!(change.loop_mode.as_deref(), Some("queue"));
        assert_eq!(change.locale, Nullable::Value("en".to_owned()));
    }
}
