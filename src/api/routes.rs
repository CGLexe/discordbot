//! REST handlers for player, queue and radio control (milestone M1).

use axum::extract::rejection::JsonRejection;
use axum::extract::{FromRequestParts, Path, State};
use axum::http::request::Parts;
use axum::Json;
use serde::Deserialize;

use super::control::{
    station_catalog, ActionResponse, ApiError, JumpOutcome, PlayOutcome, PlayerDto, QueueEntryDto,
    RadioOutcome, RemovedOutcome, SeekOutcome, ShuffleOutcome, StationDto, VolumeOutcome,
};
use super::ApiState;
use crate::playback::ops::{MAX_VOLUME, MIN_VOLUME};

/// Body of `POST /player/play` and `POST /queue`.
#[derive(Debug, Deserialize)]
pub struct PlayRequest {
    pub query: String,
}

/// Body of `POST /player/seek`.
#[derive(Debug, Deserialize)]
pub struct SeekRequest {
    pub position: String,
}

/// Body of `PUT /player/volume`.
#[derive(Debug, Deserialize)]
pub struct VolumeRequest {
    pub volume: u16,
}

/// Body of `POST /radio`.
#[derive(Debug, Deserialize)]
pub struct RadioRequest {
    pub station: String,
}

/// Guild id from the path; an unparsable id can never have a player.
pub struct GuildPath(pub u64);

impl<S: Send + Sync> FromRequestParts<S> for GuildPath {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let Path(raw) = Path::<String>::from_request_parts(parts, state)
            .await
            .map_err(|_| ApiError::NoPlayer)?;
        raw.parse::<u64>()
            .map(GuildPath)
            .map_err(|_| ApiError::NoPlayer)
    }
}

/// Guild and 1-based queue index from `/guilds/{id}/queue/{index}`.
pub struct QueuePath {
    pub guild: u64,
    pub index: usize,
}

impl<S: Send + Sync> FromRequestParts<S> for QueuePath {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let Path((guild, index)) = Path::<(String, String)>::from_request_parts(parts, state)
            .await
            .map_err(|_| ApiError::InvalidIndex)?;
        let guild = guild.parse::<u64>().map_err(|_| ApiError::NoPlayer)?;
        let index = index
            .parse::<usize>()
            .ok()
            .filter(|index| *index > 0)
            .ok_or(ApiError::InvalidIndex)?;
        Ok(QueuePath { guild, index })
    }
}

/// Decode a JSON body, mapping a malformed one onto the route's domain error.
fn body<T>(body: Result<Json<T>, JsonRejection>, fallback: ApiError) -> Result<T, ApiError> {
    body.map(|Json(value)| value).map_err(|_| fallback)
}

/// Read the current player of a guild.
///
/// # Errors
///
/// Returns `409 no_player` when the guild has no player.
pub async fn player(
    State(state): State<ApiState>,
    GuildPath(guild): GuildPath,
) -> Result<Json<PlayerDto>, ApiError> {
    Ok(Json(state.control.player(guild).await?))
}

/// Play a query (or enqueue it) in a guild.
///
/// # Errors
///
/// Returns `409 no_player` without a player, `400 invalid_query` for an empty query and `502 lavalink_error` when the node fails.
pub async fn play(
    State(state): State<ApiState>,
    GuildPath(guild): GuildPath,
    request: Result<Json<PlayRequest>, JsonRejection>,
) -> Result<Json<PlayOutcome>, ApiError> {
    let request = body(request, ApiError::InvalidQuery)?;
    Ok(Json(state.control.play(guild, &request.query).await?))
}

/// Pause the player.
///
/// # Errors
///
/// Returns `409 no_player` when the guild has no player.
pub async fn pause(
    State(state): State<ApiState>,
    GuildPath(guild): GuildPath,
) -> Result<Json<ActionResponse>, ApiError> {
    Ok(Json(state.control.set_paused(guild, true).await?))
}

/// Resume the player.
///
/// # Errors
///
/// Returns `409 no_player` when the guild has no player.
pub async fn resume(
    State(state): State<ApiState>,
    GuildPath(guild): GuildPath,
) -> Result<Json<ActionResponse>, ApiError> {
    Ok(Json(state.control.set_paused(guild, false).await?))
}

/// Skip the current track.
///
/// # Errors
///
/// Returns `409 no_player` or `409 empty` without a player or a current track.
pub async fn skip(
    State(state): State<ApiState>,
    GuildPath(guild): GuildPath,
) -> Result<Json<ActionResponse>, ApiError> {
    Ok(Json(state.control.skip(guild).await?))
}

/// Clear the queue and stop playback.
///
/// # Errors
///
/// Returns `409 no_player` when the guild has no player.
pub async fn stop(
    State(state): State<ApiState>,
    GuildPath(guild): GuildPath,
) -> Result<Json<ActionResponse>, ApiError> {
    Ok(Json(state.control.stop(guild).await?))
}

/// Seek to an absolute or relative position.
///
/// # Errors
///
/// Returns `409 no_player`, `400 invalid_seek` for a bad position and `502 lavalink_error` when the node fails.
pub async fn seek(
    State(state): State<ApiState>,
    GuildPath(guild): GuildPath,
    request: Result<Json<SeekRequest>, JsonRejection>,
) -> Result<Json<SeekOutcome>, ApiError> {
    let request = body(request, ApiError::InvalidSeek)?;
    Ok(Json(state.control.seek(guild, &request.position).await?))
}

/// Change the volume within the allowed range.
///
/// # Errors
///
/// Returns `409 no_player` and `400 invalid_volume` outside the range.
pub async fn volume(
    State(state): State<ApiState>,
    GuildPath(guild): GuildPath,
    request: Result<Json<VolumeRequest>, JsonRejection>,
) -> Result<Json<VolumeOutcome>, ApiError> {
    let request = body(request, ApiError::InvalidVolume)?;
    if !(MIN_VOLUME..=MAX_VOLUME).contains(&request.volume) {
        return Err(ApiError::InvalidVolume);
    }
    Ok(Json(state.control.volume(guild, request.volume).await?))
}

/// List the queue of a guild.
///
/// # Errors
///
/// Returns `409 no_player` when the guild has no player.
pub async fn queue(
    State(state): State<ApiState>,
    GuildPath(guild): GuildPath,
) -> Result<Json<Vec<QueueEntryDto>>, ApiError> {
    Ok(Json(state.control.queue(guild).await?))
}

/// Add a query to the queue.
///
/// # Errors
///
/// Returns `409 no_player`, `409 queue_full`, `400 invalid_query` and `502 lavalink_error`.
pub async fn enqueue(
    State(state): State<ApiState>,
    GuildPath(guild): GuildPath,
    request: Result<Json<PlayRequest>, JsonRejection>,
) -> Result<Json<PlayOutcome>, ApiError> {
    let request = body(request, ApiError::InvalidQuery)?;
    Ok(Json(state.control.play(guild, &request.query).await?))
}

/// Remove one entry from the queue.
///
/// # Errors
///
/// Returns `409 no_player` and `400 invalid_index` for an out-of-range index.
pub async fn queue_remove(
    State(state): State<ApiState>,
    QueuePath { guild, index }: QueuePath,
) -> Result<Json<RemovedOutcome>, ApiError> {
    Ok(Json(state.control.queue_remove(guild, index).await?))
}

/// Jump to one entry of the queue.
///
/// # Errors
///
/// Returns `409 no_player` and `400 invalid_index` for an out-of-range index.
pub async fn queue_jump(
    State(state): State<ApiState>,
    QueuePath { guild, index }: QueuePath,
) -> Result<Json<JumpOutcome>, ApiError> {
    Ok(Json(state.control.queue_jump(guild, index).await?))
}

/// Shuffle the queue.
///
/// # Errors
///
/// Returns `409 no_player` and `409 loop_active` while a repeat mode is on.
pub async fn queue_shuffle(
    State(state): State<ApiState>,
    GuildPath(guild): GuildPath,
) -> Result<Json<ShuffleOutcome>, ApiError> {
    Ok(Json(state.control.queue_shuffle(guild).await?))
}

pub async fn radio_stations() -> Json<Vec<StationDto>> {
    Json(station_catalog())
}

/// Play one of the curated radio stations.
///
/// # Errors
///
/// Returns `409 no_player`, `400 invalid_station` for an unknown station and `502 lavalink_error`.
pub async fn radio(
    State(state): State<ApiState>,
    GuildPath(guild): GuildPath,
    request: Result<Json<RadioRequest>, JsonRejection>,
) -> Result<Json<RadioOutcome>, ApiError> {
    let request = body(request, ApiError::InvalidStation)?;
    Ok(Json(state.control.radio(guild, &request.station).await?))
}
