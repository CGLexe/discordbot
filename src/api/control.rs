//! Typed control surface between the HTTP API and the bot's playback core.
//!
//! Handlers never talk to Lavalink directly: they call [`PlayerControl`],
//! whose production implementation ([`BotControl`]) reuses the same
//! operations as the slash commands (`playback::ops`, `queue::ops`,
//! `commands::play`) under the per-guild operation lock. Tests substitute a
//! stub, so the HTTP layer can be exercised without a live node.

use std::collections::BTreeSet;
use std::future::Future;
use std::pin::Pin;

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use lavalink_rs::model::track::TrackData;
use serde::Serialize;
use serenity::model::id::GuildId;

use crate::audio::loader::{load_tracks, track_url, LoadedTracks};
use crate::audio::looping::strip_loop_markers;
use crate::audio::query::classify;
use crate::audio::radio;
use crate::commands::play::{enqueue_track, EnqueueOutcome, QueueSlot};
use crate::error::BotError;
use crate::playback::ops::{require_player, resolve_seek_input, seek_to, set_paused, set_volume};
use crate::queue::{jump_plan, shuffle, time_seed, zero_based, MAX_QUEUE_SIZE};
use crate::state::{BotData, LoopMode};
use crate::ui::now_playing;

/// Name recorded as the requester of tracks started from the API.
pub const API_REQUESTER: &str = "API";
/// Stable id recorded next to [`API_REQUESTER`] for statistics.
pub const API_REQUESTER_ID: &str = "api";

/// Error returned by [`PlayerControl`] operations.
///
/// Each variant maps to one HTTP status and one stable `code` in the
/// `application/problem+json` body. Messages are fixed English contract text:
/// they never include paths, tokens or Lavalink internals.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApiError {
    /// No Lavalink player exists for the guild.
    NoPlayer,
    /// The queue already holds the maximum number of tracks.
    QueueFull,
    /// A 1-based queue index is zero or beyond the queue.
    InvalidIndex,
    /// The volume is outside the 0..=150 range.
    InvalidVolume,
    /// The seek position cannot be parsed or exceeds the track.
    InvalidSeek,
    /// The playback query is empty or malformed.
    InvalidQuery,
    /// The radio station id or name is unknown.
    InvalidStation,
    /// The audio backend failed the request.
    Lavalink,
    /// The load produced no tracks.
    Empty,
    /// A repeat mode is active and the operation would scramble its copies.
    LoopActive,
    /// The DJ role is not a numeric role id.
    InvalidDjRole,
    /// The language is not supported.
    InvalidLocale,
    /// The repeat mode is not `off`, `track` or `queue`.
    InvalidLoopMode,
    /// The request body is malformed.
    InvalidSetting,
    /// The user id in the path is not numeric.
    InvalidUser,
    /// The guild id in the body is not numeric.
    InvalidGuild,
    /// The requested playlist does not exist.
    PlaylistNotFound,
    /// The playlist name is empty or too long.
    InvalidPlaylistName,
    /// The user already has the maximum number of playlists.
    TooManyPlaylists,
    /// There is nothing to save as a playlist.
    EmptyPlaylist,
    /// A persisted store could not be read or written.
    Storage,
    /// No bearer token, or one that is not valid.
    Unauthorized,
    /// The principal may not perform this action.
    Forbidden,
    /// Discord login is not configured on this bot.
    OAuthDisabled,
    /// Discord rejected the login code.
    OAuthRejected,
    /// Discord could not be reached.
    DiscordUnavailable,
}

impl ApiError {
    /// HTTP status for this error.
    #[must_use]
    pub fn status(self) -> StatusCode {
        match self {
            // 404: missing endpoint or resource.
            Self::Empty | Self::PlaylistNotFound => StatusCode::NOT_FOUND,
            // 409: the request conflicts with the current state.
            Self::NoPlayer
            | Self::QueueFull
            | Self::LoopActive
            | Self::TooManyPlaylists
            | Self::EmptyPlaylist => StatusCode::CONFLICT,
            Self::InvalidIndex
            | Self::InvalidVolume
            | Self::InvalidSeek
            | Self::InvalidQuery
            | Self::InvalidStation
            | Self::InvalidDjRole
            | Self::InvalidLocale
            | Self::InvalidLoopMode
            | Self::InvalidSetting
            | Self::InvalidUser
            | Self::InvalidGuild
            | Self::InvalidPlaylistName => StatusCode::BAD_REQUEST,
            Self::Storage => StatusCode::INTERNAL_SERVER_ERROR,
            Self::Lavalink | Self::DiscordUnavailable => StatusCode::BAD_GATEWAY,
            Self::Unauthorized | Self::OAuthRejected => StatusCode::UNAUTHORIZED,
            Self::Forbidden => StatusCode::FORBIDDEN,
            Self::OAuthDisabled => StatusCode::SERVICE_UNAVAILABLE,
        }
    }

    /// Stable machine-readable code for the problem body.
    #[must_use]
    pub fn code(self) -> &'static str {
        match self {
            Self::NoPlayer => "no_player",
            Self::QueueFull => "queue_full",
            Self::InvalidIndex => "invalid_index",
            Self::InvalidVolume => "invalid_volume",
            Self::InvalidSeek => "invalid_seek",
            Self::InvalidQuery => "invalid_query",
            Self::InvalidStation => "invalid_station",
            Self::Lavalink => "lavalink_error",
            Self::Empty => "empty",
            Self::LoopActive => "loop_active",
            Self::InvalidDjRole => "invalid_dj_role",
            Self::InvalidLocale => "invalid_locale",
            Self::InvalidLoopMode => "invalid_loop_mode",
            Self::InvalidSetting => "invalid_setting",
            Self::InvalidUser => "invalid_user",
            Self::InvalidGuild => "invalid_guild_id",
            Self::PlaylistNotFound => "playlist_not_found",
            Self::InvalidPlaylistName => "invalid_playlist_name",
            Self::TooManyPlaylists => "too_many_playlists",
            Self::EmptyPlaylist => "empty_playlist",
            Self::Storage => "storage_error",
            Self::Unauthorized => "unauthorized",
            Self::Forbidden => "forbidden",
            Self::OAuthDisabled => "oauth_disabled",
            Self::OAuthRejected => "oauth_rejected",
            Self::DiscordUnavailable => "discord_unavailable",
        }
    }

    /// Human-readable message for the problem body.
    #[must_use]
    pub fn message(self) -> &'static str {
        match self {
            Self::NoPlayer => {
                "No active player in this guild. Join a voice channel in Discord with /join first."
            }
            Self::QueueFull => "The queue is full. Wait for a few tracks to play.",
            Self::InvalidIndex => "That queue position is invalid.",
            Self::InvalidVolume => "Volume must be between 0 and 150.",
            Self::InvalidSeek => "That position is invalid or outside the current track.",
            Self::InvalidQuery => "The playback query is empty or invalid.",
            Self::InvalidStation => "That radio station does not exist.",
            Self::Lavalink => "The audio backend could not complete the request.",
            Self::Empty => "No tracks were found.",
            Self::LoopActive => "Turn off repeat with /loop_mode off before shuffling the queue.",
            Self::InvalidDjRole => "The DJ role id is invalid.",
            Self::InvalidLocale => "That language is not supported.",
            Self::InvalidLoopMode => "Repeat mode must be off, track or queue.",
            Self::InvalidSetting => "The request body is invalid.",
            Self::InvalidUser => "That user id is invalid.",
            Self::InvalidGuild => "That guild id is invalid.",
            Self::PlaylistNotFound => "That playlist does not exist.",
            Self::InvalidPlaylistName => "The playlist name is empty or too long.",
            Self::TooManyPlaylists => "You already have the maximum number of playlists.",
            Self::EmptyPlaylist => "There is nothing to save as a playlist.",
            Self::Storage => "The bot could not persist the change.",
            Self::Unauthorized => "Missing or invalid bearer token.",
            Self::Forbidden => "This action is not allowed for this user.",
            Self::OAuthDisabled => "Discord login is not configured on this bot.",
            Self::OAuthRejected => "Discord rejected the login code.",
            Self::DiscordUnavailable => "Discord could not be reached.",
        }
    }
}

impl From<BotError> for ApiError {
    /// Map a bot error onto the closest API error without exposing details.
    fn from(error: BotError) -> Self {
        match error {
            BotError::NoActivePlayer | BotError::QueueEmpty => Self::NoPlayer,
            BotError::InvalidQueueIndex(_) => Self::InvalidIndex,
            BotError::InvalidVolume(_) => Self::InvalidVolume,
            BotError::InvalidSeek(_) => Self::InvalidSeek,
            BotError::InvalidQuery(_) => Self::InvalidQuery,
            _ => Self::Lavalink,
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        crate::api::problem(self.status(), self.code(), self.message())
    }
}

/// Snapshot of the active player in one guild.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PlayerDto {
    pub title: String,
    pub author: String,
    pub requester: String,
    pub position_ms: u64,
    pub length_ms: Option<u64>,
    pub volume: u16,
    pub loop_mode: String,
    pub filter: String,
    pub paused: bool,
    pub connected: bool,
    pub queued: usize,
}

/// One queued track with its 1-based position.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct QueueEntryDto {
    pub index: usize,
    pub title: String,
    pub author: String,
    pub uri: String,
    pub duration_ms: Option<u64>,
    pub requester: String,
}

/// Result of a play or enqueue request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct PlayOutcome {
    /// Playback started immediately because nothing was playing.
    pub started: bool,
    /// Tracks added to the queue.
    pub queued: usize,
}

/// Generic acknowledgement for mutations with no payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ActionResponse {
    pub ok: bool,
}

impl ActionResponse {
    /// The only successful value.
    pub const OK: Self = Self { ok: true };
}

/// Applied seek position.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct SeekOutcome {
    pub position_ms: u64,
}

/// Applied volume.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct VolumeOutcome {
    pub volume: u16,
}

/// Removed queue entry (1-based).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct RemovedOutcome {
    pub index: usize,
}

/// Track that was jumped to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct JumpOutcome {
    pub title: String,
}

/// Number of entries shuffled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ShuffleOutcome {
    pub shuffled: usize,
}

/// Result of a radio request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RadioOutcome {
    pub station: String,
    pub name: String,
    pub started: bool,
    pub queued: usize,
}

/// Public catalog entry of a radio station.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct StationDto {
    pub id: &'static str,
    pub name: &'static str,
    pub genre: &'static str,
}

/// Boxed future returned by [`PlayerControl`] methods.
pub type ControlFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, ApiError>> + Send + 'a>>;

/// Operations the API exposes over the bot's playback core.
///
/// The production implementation is [`BotControl`]; tests use a stub so no
/// route test needs Discord or Lavalink.
pub trait PlayerControl: Send + Sync {
    /// Current player snapshot for one guild.
    fn player(&self, guild_id: u64) -> ControlFuture<'_, PlayerDto>;
    /// Guilds that currently have a Lavalink player.
    fn guilds_with_player(&self) -> ControlFuture<'_, Vec<u64>>;
    /// Resolve a query and play or queue it.
    fn play(&self, guild_id: u64, query: &str) -> ControlFuture<'_, PlayOutcome>;
    /// Pause or resume the current track.
    fn set_paused(&self, guild_id: u64, paused: bool) -> ControlFuture<'_, ActionResponse>;
    /// Skip the current track.
    fn skip(&self, guild_id: u64) -> ControlFuture<'_, ActionResponse>;
    /// Stop playback and clear the queue.
    fn stop(&self, guild_id: u64) -> ControlFuture<'_, ActionResponse>;
    /// Seek by absolute or relative position text.
    fn seek(&self, guild_id: u64, position: &str) -> ControlFuture<'_, SeekOutcome>;
    /// Set the player volume (0..=150).
    fn volume(&self, guild_id: u64, volume: u16) -> ControlFuture<'_, VolumeOutcome>;
    /// All queued tracks with 1-based indices.
    fn queue(&self, guild_id: u64) -> ControlFuture<'_, Vec<QueueEntryDto>>;
    /// Remove one queued track by 1-based index.
    fn queue_remove(&self, guild_id: u64, index: usize) -> ControlFuture<'_, RemovedOutcome>;
    /// Jump to one queued track by 1-based index.
    fn queue_jump(&self, guild_id: u64, index: usize) -> ControlFuture<'_, JumpOutcome>;
    /// Shuffle the queue, dropping injected loop copies.
    fn queue_shuffle(&self, guild_id: u64) -> ControlFuture<'_, ShuffleOutcome>;
    /// Play a curated radio station.
    fn radio(&self, guild_id: u64, station: &str) -> ControlFuture<'_, RadioOutcome>;
}

/// Every station in the catalog: curated entries first, then `DISCORD_BOT_RADIO_EXTRA`.
#[must_use]
pub fn station_catalog() -> Vec<StationDto> {
    radio::STATIONS
        .iter()
        .chain(radio::extras())
        .map(|station| StationDto {
            id: station.id,
            name: station.name,
            genre: station.genre,
        })
        .collect()
}

/// Production [`PlayerControl`] over a clone of the bot's shared state.
pub struct BotControl {
    data: BotData,
}

impl BotControl {
    /// Wrap a clone of the bot state.
    #[must_use]
    pub fn new(data: BotData) -> Self {
        Self { data }
    }

    /// Hold the guild's playback mutex for one mutation.
    async fn lock_guild(&self, guild_id: GuildId) -> tokio::sync::OwnedMutexGuard<()> {
        self.data.guild_lock(guild_id).await.lock_owned().await
    }

    /// Read the player DTO from the same view the Now Playing embed uses.
    async fn player_now(&self, guild_id: u64) -> Result<PlayerDto, ApiError> {
        let guild = GuildId::new(guild_id);
        let view = now_playing::collect_view(&self.data, guild)
            .await
            .map_err(ApiError::from)?;
        let queued = match self.data.lavalink.get_player_context(guild_id) {
            Some(context) => context
                .get_queue()
                .get_count()
                .await
                .map_err(|_| ApiError::Lavalink)?,
            None => 0,
        };
        Ok(PlayerDto {
            title: view.title,
            author: view.author,
            requester: view.requester,
            position_ms: view.position_ms,
            length_ms: view.length_ms,
            volume: view.volume,
            loop_mode: view.loop_mode,
            filter: view.active_filter,
            paused: view.paused,
            connected: view.connected,
            queued,
        })
    }

    /// Resolve and enqueue a query; the caller holds the guild lock.
    async fn play_locked(&self, guild: GuildId, raw: &str) -> Result<PlayOutcome, ApiError> {
        let player_ctx = self
            .data
            .lavalink
            .get_player_context(guild.get())
            .ok_or(ApiError::NoPlayer)?;
        // A manual play supersedes any pending autoplay resolution.
        if let Some(session) = self.data.guild_states.existing_session(guild.get()) {
            session.autoplay.cancel();
        }
        let query = classify(raw).map_err(|_| ApiError::InvalidQuery)?;
        let loaded = load_tracks(&self.data.lavalink, guild.get(), &query)
            .await
            .map_err(ApiError::from)?;
        match loaded {
            LoadedTracks::Single(track) | LoadedTracks::SearchResult(track) => match enqueue_track(
                &player_ctx,
                track,
                API_REQUESTER,
                API_REQUESTER_ID,
                QueueSlot::Back,
            )
            .await
            .map_err(ApiError::from)?
            {
                EnqueueOutcome::Started => Ok(PlayOutcome {
                    started: true,
                    queued: 0,
                }),
                EnqueueOutcome::Queued => Ok(PlayOutcome {
                    started: false,
                    queued: 1,
                }),
                EnqueueOutcome::Full => Err(ApiError::QueueFull),
            },
            LoadedTracks::Playlist { tracks, .. } => {
                if tracks.is_empty() {
                    return Err(ApiError::Empty);
                }
                let queue_ref = player_ctx.get_queue();
                let existing = queue_ref
                    .get_count()
                    .await
                    .map_err(|_| ApiError::Lavalink)?;
                let capacity = MAX_QUEUE_SIZE.saturating_sub(existing);
                if capacity == 0 {
                    return Err(ApiError::QueueFull);
                }
                let batch: Vec<_> = tracks.into_iter().take(capacity).collect();
                let added = batch.len();
                for mut track in batch {
                    track.user_data = Some(serde_json::json!({
                        "requester": API_REQUESTER,
                        "requester_id": API_REQUESTER_ID,
                    }));
                    queue_ref
                        .push_to_back(track)
                        .map_err(|_| ApiError::Lavalink)?;
                }
                let player = player_ctx
                    .get_player()
                    .await
                    .map_err(|_| ApiError::Lavalink)?;
                let started = player.track.is_none();
                if started {
                    let _ = player_ctx.skip();
                }
                Ok(PlayOutcome {
                    started,
                    queued: added,
                })
            }
            LoadedTracks::Empty => Err(ApiError::Empty),
        }
    }
}

impl PlayerControl for BotControl {
    fn player(&self, guild_id: u64) -> ControlFuture<'_, PlayerDto> {
        Box::pin(async move { self.player_now(guild_id).await })
    }

    fn guilds_with_player(&self) -> ControlFuture<'_, Vec<u64>> {
        Box::pin(async move {
            let mut ids: BTreeSet<u64> = self.data.guild_states.guild_ids().into_iter().collect();
            if let Some(handles) = self.data.guild_states.runtime() {
                ids.extend(handles.cache.guilds().into_iter().map(GuildId::get));
            }
            Ok(ids
                .into_iter()
                .filter(|id| self.data.lavalink.get_player_context(*id).is_some())
                .collect())
        })
    }

    fn play(&self, guild_id: u64, query: &str) -> ControlFuture<'_, PlayOutcome> {
        let query = query.to_owned();
        Box::pin(async move {
            let guild = GuildId::new(guild_id);
            let _guard = self.lock_guild(guild).await;
            self.play_locked(guild, &query).await
        })
    }

    fn set_paused(&self, guild_id: u64, paused: bool) -> ControlFuture<'_, ActionResponse> {
        Box::pin(async move {
            let guild = GuildId::new(guild_id);
            let _guard = self.lock_guild(guild).await;
            set_paused(&self.data, guild, paused)
                .await
                .map_err(ApiError::from)?;
            Ok(ActionResponse::OK)
        })
    }

    fn skip(&self, guild_id: u64) -> ControlFuture<'_, ActionResponse> {
        Box::pin(async move {
            let guild = GuildId::new(guild_id);
            let _guard = self.lock_guild(guild).await;
            let player_ctx = require_player(&self.data, guild).map_err(ApiError::from)?;
            player_ctx.skip().map_err(|_| ApiError::Lavalink)?;
            let session = self.data.guild_states.session(guild.get());
            session.autoplay.cancel();
            session.details.lock().await.bump_control_generation();
            Ok(ActionResponse::OK)
        })
    }

    fn stop(&self, guild_id: u64) -> ControlFuture<'_, ActionResponse> {
        Box::pin(async move {
            let guild = GuildId::new(guild_id);
            let _guard = self.lock_guild(guild).await;
            let player_ctx = require_player(&self.data, guild).map_err(ApiError::from)?;
            let queue_ref = player_ctx.get_queue();
            queue_ref.clear().map_err(|_| ApiError::Lavalink)?;
            player_ctx
                .stop_now()
                .await
                .map_err(|_| ApiError::Lavalink)?;
            let session = self.data.guild_states.session(guild.get());
            session.autoplay.cancel();
            session.details.lock().await.bump_control_generation();
            Ok(ActionResponse::OK)
        })
    }

    fn seek(&self, guild_id: u64, position: &str) -> ControlFuture<'_, SeekOutcome> {
        let position = position.to_owned();
        Box::pin(async move {
            let guild = GuildId::new(guild_id);
            let _guard = self.lock_guild(guild).await;
            let player_ctx = require_player(&self.data, guild).map_err(ApiError::from)?;
            let player = player_ctx
                .get_player()
                .await
                .map_err(|_| ApiError::Lavalink)?;
            let track = player.track.ok_or(ApiError::NoPlayer)?;
            let target = resolve_seek_input(
                &position,
                player.state.position,
                track.info.is_seekable,
                track.info.is_stream,
                track.info.length,
            )
            .map_err(|_| ApiError::InvalidSeek)?;
            let position_ms = seek_to(&self.data, guild, target)
                .await
                .map_err(ApiError::from)?;
            Ok(SeekOutcome { position_ms })
        })
    }

    fn volume(&self, guild_id: u64, volume: u16) -> ControlFuture<'_, VolumeOutcome> {
        Box::pin(async move {
            let guild = GuildId::new(guild_id);
            let _guard = self.lock_guild(guild).await;
            let applied = set_volume(&self.data, guild, volume)
                .await
                .map_err(ApiError::from)?;
            crate::commands::save_guild_playback(&self.data, guild).await;
            Ok(VolumeOutcome { volume: applied })
        })
    }

    fn queue(&self, guild_id: u64) -> ControlFuture<'_, Vec<QueueEntryDto>> {
        Box::pin(async move {
            let guild = GuildId::new(guild_id);
            let player_ctx = require_player(&self.data, guild).map_err(ApiError::from)?;
            let queued = player_ctx
                .get_queue()
                .get_queue()
                .await
                .map_err(|_| ApiError::Lavalink)?;
            Ok(queued
                .iter()
                .take(MAX_QUEUE_SIZE)
                .enumerate()
                .map(|(index, item)| queue_entry(index + 1, &item.track))
                .collect())
        })
    }

    fn queue_remove(&self, guild_id: u64, index: usize) -> ControlFuture<'_, RemovedOutcome> {
        Box::pin(async move {
            let guild = GuildId::new(guild_id);
            let _guard = self.lock_guild(guild).await;
            let player_ctx = require_player(&self.data, guild).map_err(ApiError::from)?;
            let queue_ref = player_ctx.get_queue();
            let queued = queue_ref
                .get_queue()
                .await
                .map_err(|_| ApiError::Lavalink)?;
            let zero_based = zero_based(index, queued.len()).map_err(|_| ApiError::InvalidIndex)?;
            queue_ref
                .remove(zero_based)
                .map_err(|_| ApiError::Lavalink)?;
            Ok(RemovedOutcome { index })
        })
    }

    fn queue_jump(&self, guild_id: u64, index: usize) -> ControlFuture<'_, JumpOutcome> {
        Box::pin(async move {
            let guild = GuildId::new(guild_id);
            let _guard = self.lock_guild(guild).await;
            let player_ctx = require_player(&self.data, guild).map_err(ApiError::from)?;
            let queue_ref = player_ctx.get_queue();
            let queued = queue_ref
                .get_queue()
                .await
                .map_err(|_| ApiError::Lavalink)?;
            let (target, rest) = jump_plan(queued, index).map_err(|_| ApiError::InvalidIndex)?;
            let title = target.track.info.title.clone();
            queue_ref.replace(rest).map_err(|_| ApiError::Lavalink)?;
            queue_ref
                .push_to_front(target)
                .map_err(|_| ApiError::Lavalink)?;
            player_ctx.skip().map_err(|_| ApiError::Lavalink)?;
            self.data
                .guild_states
                .session(guild.get())
                .details
                .lock()
                .await
                .bump_control_generation();
            Ok(JumpOutcome { title })
        })
    }

    fn queue_shuffle(&self, guild_id: u64) -> ControlFuture<'_, ShuffleOutcome> {
        Box::pin(async move {
            let guild = GuildId::new(guild_id);
            let _guard = self.lock_guild(guild).await;
            let player_ctx = require_player(&self.data, guild).map_err(ApiError::from)?;
            let queue_ref = player_ctx.get_queue();
            let mut queued = queue_ref
                .get_queue()
                .await
                .map_err(|_| ApiError::Lavalink)?;

            // Queue repeat pushes whole cycles whose interior copies carry no
            // marker, so they cannot be told apart and stripped reliably.
            // Reject instead, like /shuffleq does.
            let session = self.data.guild_states.session(guild.get());
            if session.loop_control.mode() != LoopMode::Off {
                return Err(ApiError::LoopActive);
            }
            strip_loop_markers(&mut queued);
            if queued.len() < 2 {
                queue_ref.replace(queued).map_err(|_| ApiError::Lavalink)?;
                return Ok(ShuffleOutcome { shuffled: 0 });
            }
            let shuffled = queued.len();
            shuffle(&mut queued, time_seed());
            queue_ref.replace(queued).map_err(|_| ApiError::Lavalink)?;
            Ok(ShuffleOutcome { shuffled })
        })
    }

    fn radio(&self, guild_id: u64, station: &str) -> ControlFuture<'_, RadioOutcome> {
        let requested = station.to_owned();
        Box::pin(async move {
            let selected = radio::resolve(&requested).ok_or(ApiError::InvalidStation)?;
            let query = classify(selected.url).map_err(|_| ApiError::InvalidStation)?;
            let guild = GuildId::new(guild_id);
            let _guard = self.lock_guild(guild).await;
            let player_ctx = self
                .data
                .lavalink
                .get_player_context(guild_id)
                .ok_or(ApiError::NoPlayer)?;
            let loaded = load_tracks(&self.data.lavalink, guild_id, &query)
                .await
                .map_err(ApiError::from)?;
            let track = match loaded {
                LoadedTracks::Single(track) | LoadedTracks::SearchResult(track) => track,
                LoadedTracks::Playlist { mut tracks, .. } if !tracks.is_empty() => tracks.remove(0),
                LoadedTracks::Playlist { .. } | LoadedTracks::Empty => return Err(ApiError::Empty),
            };
            let (started, queued) = match enqueue_track(
                &player_ctx,
                track,
                API_REQUESTER,
                API_REQUESTER_ID,
                QueueSlot::Back,
            )
            .await
            .map_err(ApiError::from)?
            {
                EnqueueOutcome::Started => (true, 0),
                EnqueueOutcome::Queued => (false, 1),
                EnqueueOutcome::Full => return Err(ApiError::QueueFull),
            };
            Ok(RadioOutcome {
                station: selected.id.to_owned(),
                name: selected.name.to_owned(),
                started,
                queued,
            })
        })
    }
}

/// Map one Lavalink queue entry to its API representation.
fn queue_entry(index: usize, track: &TrackData) -> QueueEntryDto {
    QueueEntryDto {
        index,
        title: track.info.title.clone(),
        author: track.info.author.clone(),
        uri: track_url(track),
        duration_ms: (!track.info.is_stream && track.info.length > 0).then_some(track.info.length),
        requester: requester_of(track),
    }
}

/// Requester stored in the track's user data, or a stable fallback.
fn requester_of(track: &TrackData) -> String {
    track
        .user_data
        .as_ref()
        .and_then(|data| data.get("requester"))
        .and_then(|value| value.as_str())
        .unwrap_or("Usuario desconocido")
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::{queue_entry, requester_of, station_catalog, ApiError, BotError, PlayerDto};
    use axum::http::StatusCode;
    use lavalink_rs::model::track::TrackData;
    use std::collections::BTreeSet;

    fn sample_player() -> PlayerDto {
        PlayerDto {
            title: "A Track".to_owned(),
            author: "An Artist".to_owned(),
            requester: "listener".to_owned(),
            position_ms: 1000,
            length_ms: Some(4000),
            volume: 100,
            loop_mode: "off".to_owned(),
            filter: "Ninguno".to_owned(),
            paused: false,
            connected: true,
            queued: 2,
        }
    }

    #[test]
    fn errors_map_to_stable_statuses_and_codes() {
        let cases = [
            (ApiError::NoPlayer, StatusCode::CONFLICT, "no_player"),
            (ApiError::QueueFull, StatusCode::CONFLICT, "queue_full"),
            (
                ApiError::InvalidIndex,
                StatusCode::BAD_REQUEST,
                "invalid_index",
            ),
            (
                ApiError::InvalidVolume,
                StatusCode::BAD_REQUEST,
                "invalid_volume",
            ),
            (
                ApiError::InvalidSeek,
                StatusCode::BAD_REQUEST,
                "invalid_seek",
            ),
            (
                ApiError::InvalidQuery,
                StatusCode::BAD_REQUEST,
                "invalid_query",
            ),
            (
                ApiError::InvalidStation,
                StatusCode::BAD_REQUEST,
                "invalid_station",
            ),
            (
                ApiError::Lavalink,
                StatusCode::BAD_GATEWAY,
                "lavalink_error",
            ),
            (ApiError::Empty, StatusCode::NOT_FOUND, "empty"),
            (ApiError::LoopActive, StatusCode::CONFLICT, "loop_active"),
        ];
        for (error, status, code) in cases {
            assert_eq!(error.status(), status, "{code}");
            assert_eq!(error.code(), code);
            assert!(!error.message().is_empty(), "{code}");
        }
        assert!(ApiError::NoPlayer.message().contains("/join"));
    }

    #[test]
    fn bot_errors_map_to_api_errors() {
        let cases = [
            (BotError::NoActivePlayer, ApiError::NoPlayer),
            (BotError::QueueEmpty, ApiError::NoPlayer),
            (
                BotError::InvalidQueueIndex("9".to_owned()),
                ApiError::InvalidIndex,
            ),
            (
                BotError::InvalidVolume("151".to_owned()),
                ApiError::InvalidVolume,
            ),
            (BotError::InvalidSeek("x".to_owned()), ApiError::InvalidSeek),
            (
                BotError::InvalidQuery("x".to_owned()),
                ApiError::InvalidQuery,
            ),
            (BotError::Lavalink("x".to_owned()), ApiError::Lavalink),
            (BotError::Track("x".to_owned()), ApiError::Lavalink),
        ];
        for (bot, expected) in cases {
            assert_eq!(ApiError::from(bot), expected);
        }
    }

    #[test]
    fn player_dto_serializes_exactly_the_contract_fields() {
        let value = serde_json::to_value(sample_player()).expect("serializable");
        let keys: BTreeSet<&str> = value
            .as_object()
            .expect("object")
            .keys()
            .map(String::as_str)
            .collect();
        let expected: BTreeSet<&str> = [
            "author",
            "connected",
            "filter",
            "length_ms",
            "loop_mode",
            "paused",
            "position_ms",
            "queued",
            "requester",
            "title",
            "volume",
        ]
        .into_iter()
        .collect();
        assert_eq!(keys, expected);
    }

    #[test]
    fn queue_entries_are_one_based_and_hide_stream_lengths() {
        let mut track = TrackData {
            encoded: "encoded".to_owned(),
            ..TrackData::default()
        };
        track.info.title = "Song".to_owned();
        track.info.author = "Artist".to_owned();
        track.info.uri = Some("https://example.com/song".to_owned());
        track.info.length = 120_000;
        track.user_data = Some(serde_json::json!({ "requester": "listener" }));

        let entry = queue_entry(3, &track);
        assert_eq!(entry.index, 3);
        assert_eq!(entry.title, "Song");
        assert_eq!(entry.author, "Artist");
        assert_eq!(entry.uri, "https://example.com/song");
        assert_eq!(entry.duration_ms, Some(120_000));
        assert_eq!(entry.requester, "listener");

        track.info.is_stream = true;
        assert_eq!(queue_entry(1, &track).duration_ms, None);
        track.info.is_stream = false;
        track.info.length = 0;
        assert_eq!(queue_entry(1, &track).duration_ms, None);
    }

    #[test]
    fn missing_requesters_fall_back_to_a_stable_label() {
        let track = TrackData::default();
        assert_eq!(requester_of(&track), "Usuario desconocido");
    }

    #[test]
    fn station_catalog_exposes_id_name_and_genre() {
        let stations = station_catalog();
        assert_eq!(stations.len(), crate::audio::radio::STATIONS.len());
        assert_eq!(stations[0].id, "paradise");
        assert_ne!(stations[0].name, "");
        assert_ne!(stations[0].genre, "");
    }
}
