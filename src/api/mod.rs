//! Authenticated HTTP API for the Discord Bot.
//!
//! Milestone M0 exposed read-only endpoints:
//!
//! - `GET /api/v1/status`: version, uptime, guild count and Lavalink state.
//! - `GET /api/v1/guilds`: per-guild queue length and playback state.
//!
//! Milestone M1 adds player, queue and radio control plus a WebSocket event
//! stream:
//!
//! - `GET/POST/PUT /api/v1/guilds/{id}/player...`: snapshot, play, pause,
//!   resume, skip, stop, seek and volume.
//! - `GET/POST/DELETE /api/v1/guilds/{id}/queue...`: list, enqueue, remove,
//!   jump and shuffle.
//! - `GET /api/v1/radio/stations` and `POST /api/v1/guilds/{id}/radio`.
//! - `WS /api/v1/events`: `hello` once, then changed player snapshots every
//!   two seconds for the requested guilds.
//!
//! Milestone M2 adds server settings, history and saved playlists:
//!
//! - `GET/PUT /api/v1/guilds/{id}/settings`: persisted preferences.
//! - `GET /api/v1/guilds/{id}/history`: recently started tracks.
//! - `GET/POST/DELETE /api/v1/users/{id}/playlists...`: list, read, save the
//!   queue as a playlist and delete.
//! - `GET /api/v1/users/{id}/stats`: listening statistics of one user.
//!
//! Remote Studio login (`DISCORD_OAUTH_CLIENT_ID/SECRET`) adds opaque
//! sessions on top of the owner token:
//!
//! - `POST /api/v1/auth/discord`: exchange a Discord code for a session.
//! - `GET /api/v1/auth/me` and `POST /api/v1/auth/logout`.
//! - `POST /api/v1/auth/revoke` (owner only): drop every session of a user.
//!
//! Every route requires `Authorization: Bearer <token>` (including the
//! WebSocket upgrade), except `POST /api/v1/auth/discord`, which carries the
//! Discord code being exchanged. Errors use `application/problem+json`. The server
//! runs on its own OS thread with a multi-thread Tokio runtime, so the
//! single-threaded gateway runtime is never blocked. Handlers reach the bot
//! through [`control::PlayerControl`], which reuses the command operations
//! under the per-guild lock.

pub mod access;
pub mod alerts;
pub mod auth;
pub mod control;
pub mod events;
pub mod library;
pub mod limits;
pub mod routes;
pub mod sessions;
pub mod stats;

use std::collections::BTreeSet;
use std::future::Future;
use std::io::ErrorKind;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::body::Body;
use axum::extract::{ConnectInfo, State};
use axum::http::{header, HeaderValue, Request, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use lavalink_rs::prelude::LavalinkClient;
use serde::Serialize;
use serenity::model::id::GuildId;

use crate::config::AppConfig;
use crate::state::{BotData, GuildStateRegistry};

use self::control::PlayerControl;

/// File inside the data directory that stores the API bearer token.
pub const API_TOKEN_FILE: &str = "api_token";
/// Random bytes in a generated token (hex-encoded to twice as many characters).
pub const API_TOKEN_BYTES: usize = 32;
/// Time the server thread gets to stop before it is detached.
const SHUTDOWN_GRACE: Duration = Duration::from_secs(5);
/// Bound for reading player state so a stalled node never hangs a request.
const PLAYBACK_TIMEOUT: Duration = Duration::from_secs(2);

/// Persisted stores shared with the slash commands and remote sessions.
#[derive(Clone)]
pub struct ApiStores {
    pub settings: Arc<crate::settings::SettingsStore>,
    pub playlists: Arc<crate::playlists::PlaylistsStore>,
    pub sessions: Arc<sessions::SessionStore>,
    pub stats: Arc<crate::stats::StatsStore>,
}

impl std::fmt::Debug for ApiStores {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ApiStores").finish_non_exhaustive()
    }
}

/// Queue length and playback state of one guild.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GuildPlayback {
    /// Tracks waiting in the guild's Lavalink queue.
    pub queued: usize,
    /// A track is loaded and not paused.
    pub playing: bool,
}

/// Boxed future returned by [`AudioProbe::guild_playback`].
pub type PlaybackFuture<'a> = Pin<Box<dyn Future<Output = GuildPlayback> + Send + 'a>>;

/// Read-only view of the audio layer used by the API.
///
/// The production implementation is [`LavalinkClient`]; tests substitute a
/// stub so the HTTP layer never needs a live node.
pub trait AudioProbe: Send + Sync {
    /// Whether the Lavalink node websocket is connected.
    fn lavalink_connected(&self) -> bool;
    /// Queue length and playback state for one guild.
    fn guild_playback(&self, guild_id: u64) -> PlaybackFuture<'_>;
}

impl AudioProbe for LavalinkClient {
    fn lavalink_connected(&self) -> bool {
        self.get_node_by_index(0)
            .is_some_and(|node| node.is_running.load(Ordering::SeqCst))
    }

    fn guild_playback(&self, guild_id: u64) -> PlaybackFuture<'_> {
        Box::pin(async move {
            let Some(context) = self.get_player_context(GuildId::new(guild_id)) else {
                return GuildPlayback::default();
            };
            let probe = async {
                let playing = context
                    .get_player()
                    .await
                    .is_ok_and(|player| player.track.is_some() && !player.paused);
                let queued = context.get_queue().get_count().await.unwrap_or(0);
                GuildPlayback { queued, playing }
            };
            if let Ok(playback) = tokio::time::timeout(PLAYBACK_TIMEOUT, probe).await {
                playback
            } else {
                tracing::debug!(guild_id, "reading Lavalink player state timed out");
                GuildPlayback::default()
            }
        })
    }
}

/// State shared by API handlers.
///
/// Only clones of internal components are stored: raw bot data, configuration
/// secrets and filesystem paths never reach a handler.
#[derive(Clone)]
pub struct ApiState {
    token: Arc<str>,
    started_at: Instant,
    guilds: Arc<GuildStateRegistry>,
    audio: Arc<dyn AudioProbe>,
    control: Arc<dyn PlayerControl>,
    /// Persisted per-guild settings shared with the slash commands.
    settings: Arc<crate::settings::SettingsStore>,
    /// Persisted per-user playlists shared with the slash commands.
    playlists: Arc<crate::playlists::PlaylistsStore>,
    /// Remote login sessions issued by the Discord OAuth flow.
    sessions: Arc<sessions::SessionStore>,
    /// Persisted per-user listening statistics shared with the slash commands.
    stats: Arc<crate::stats::StatsStore>,
    /// Discord OAuth client, when the app credentials are configured.
    oauth: Option<Arc<dyn auth::DiscordOAuth>>,
    /// Per-client and per-principal rate limits.
    limits: Arc<limits::Limits>,
    /// Notifies WebSocket connections (and the server) when the API stops.
    shutdown: tokio::sync::watch::Sender<bool>,
}

impl ApiState {
    /// Build the state from the guild registry, the audio probe, the control
    /// surface and the token.
    pub fn new(
        guilds: Arc<GuildStateRegistry>,
        stores: ApiStores,
        oauth: Option<Arc<dyn auth::DiscordOAuth>>,
        limits: Arc<limits::Limits>,
        audio: Arc<dyn AudioProbe>,
        control: Arc<dyn PlayerControl>,
        token: impl Into<Arc<str>>,
    ) -> Self {
        let (shutdown, _receiver) = tokio::sync::watch::channel(false);
        Self {
            token: token.into(),
            started_at: Instant::now(),
            guilds,
            settings: stores.settings,
            playlists: stores.playlists,
            sessions: stores.sessions,
            stats: stores.stats,
            oauth,
            limits,
            audio,
            control,
            shutdown,
        }
    }

    /// Clone the shutdown sender so `ApiServer` can stop the events stream.
    fn shutdown_sender(&self) -> tokio::sync::watch::Sender<bool> {
        self.shutdown.clone()
    }

    /// Number of guilds reported by `/status`.
    fn guild_count(&self) -> usize {
        self.guilds.runtime().map_or_else(
            || self.guilds.guild_ids().len(),
            |handles| handles.cache.guild_count(),
        )
    }

    /// Build one summary per guild known to the cache or the state registry.
    async fn guild_summaries(&self) -> Vec<GuildSummary> {
        let runtime = self.guilds.runtime();
        let mut ids: BTreeSet<u64> = self.guilds.guild_ids().into_iter().collect();
        if let Some(handles) = &runtime {
            ids.extend(handles.cache.guilds().into_iter().map(GuildId::get));
        }

        let mut summaries = Vec::with_capacity(ids.len());
        for id in ids {
            let name = runtime
                .as_ref()
                .and_then(|handles| handles.cache.guild(GuildId::new(id)))
                .map(|guild| guild.name.clone());
            let playback = self.audio.guild_playback(id).await;
            summaries.push(GuildSummary {
                id: id.to_string(),
                name,
                queued: playback.queued,
                playing: playback.playing,
            });
        }
        summaries
    }
}

impl std::fmt::Debug for ApiState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ApiState")
            .field("started_at", &self.started_at)
            .field("guilds", &self.guilds)
            .field("audio", &"dyn AudioProbe")
            .field("control", &"dyn PlayerControl")
            .field("settings", &"[store]")
            .field("playlists", &"[store]")
            .field("sessions", &"[store]")
            .field("stats", &"[store]")
            .field("oauth", &self.oauth.as_ref().map(|_| "configured"))
            .field("limits", &self.limits)
            .field("token", &"[redacted]")
            .finish_non_exhaustive()
    }
}

/// Body of `GET /api/v1/status`.
#[derive(Debug, Serialize)]
struct StatusResponse {
    version: &'static str,
    uptime_secs: u64,
    guilds: usize,
    lavalink_connected: bool,
}

/// One entry of `GET /api/v1/guilds`.
#[derive(Debug, Serialize)]
struct GuildSummary {
    id: String,
    name: Option<String>,
    queued: usize,
    playing: bool,
}

/// Error body shared by every non-2xx response.
#[derive(Debug, Serialize)]
struct Problem {
    code: &'static str,
    message: &'static str,
}

/// Assemble the API router with bearer authentication and JSON errors.
pub fn router(state: ApiState) -> Router {
    let routes = Router::new()
        .route("/api/v1/status", get(status))
        .route("/api/v1/health", get(health))
        .route("/api/v1/guilds", get(list_guilds))
        .route("/api/v1/guilds/{id}/player", get(routes::player))
        .route("/api/v1/guilds/{id}/player/play", post(routes::play))
        .route("/api/v1/guilds/{id}/player/pause", post(routes::pause))
        .route("/api/v1/guilds/{id}/player/resume", post(routes::resume))
        .route("/api/v1/guilds/{id}/player/skip", post(routes::skip))
        .route("/api/v1/guilds/{id}/player/stop", post(routes::stop))
        .route("/api/v1/guilds/{id}/player/seek", post(routes::seek))
        .route("/api/v1/guilds/{id}/player/volume", put(routes::volume))
        .route(
            "/api/v1/guilds/{id}/queue",
            get(routes::queue).post(routes::enqueue),
        )
        .route(
            "/api/v1/guilds/{id}/queue/{index}",
            delete(routes::queue_remove),
        )
        .route(
            "/api/v1/guilds/{id}/queue/{index}/jump",
            post(routes::queue_jump),
        )
        .route(
            "/api/v1/guilds/{id}/queue/shuffle",
            post(routes::queue_shuffle),
        )
        .route("/api/v1/radio/stations", get(routes::radio_stations))
        .route("/api/v1/guilds/{id}/radio", post(routes::radio))
        .route(
            "/api/v1/guilds/{id}/settings",
            get(library::settings).put(library::update_settings),
        )
        .route("/api/v1/guilds/{id}/history", get(library::history))
        .route("/api/v1/users/{id}/stats", get(stats::user_stats))
        .route(
            "/api/v1/users/{id}/playlists",
            get(library::playlists).post(library::save_playlist),
        )
        .route(
            "/api/v1/users/{id}/playlists/{name}",
            get(library::playlist).delete(library::delete_playlist),
        )
        .route("/api/v1/auth/discord", post(auth::discord_login))
        .route("/api/v1/auth/me", get(auth::me))
        .route("/api/v1/auth/logout", post(auth::logout))
        .route("/api/v1/auth/revoke", post(auth::revoke_user))
        .route("/api/v1/events", get(events::events))
        .layer(middleware::from_fn_with_state(
            state.clone(),
            require_bearer,
        ));

    Router::new()
        .merge(routes)
        .fallback(not_found)
        .with_state(state)
}

async fn status(State(state): State<ApiState>) -> Json<StatusResponse> {
    Json(StatusResponse {
        version: env!("CARGO_PKG_VERSION"),
        uptime_secs: state.started_at.elapsed().as_secs(),
        guilds: state.guild_count(),
        lavalink_connected: state.audio.lavalink_connected(),
    })
}

/// Body of `GET /api/v1/health`.
#[derive(Debug, Serialize, PartialEq, Eq)]
struct HealthResponse {
    status: &'static str,
    lavalink_connected: bool,
    uptime_secs: u64,
}

/// Decide the health response from the audio state.
fn health_payload(connected: bool, uptime_secs: u64) -> (StatusCode, HealthResponse) {
    if connected {
        (
            StatusCode::OK,
            HealthResponse {
                status: "ok",
                lavalink_connected: true,
                uptime_secs,
            },
        )
    } else {
        (
            StatusCode::SERVICE_UNAVAILABLE,
            HealthResponse {
                status: "degraded",
                lavalink_connected: false,
                uptime_secs,
            },
        )
    }
}

async fn health(State(state): State<ApiState>) -> (StatusCode, Json<HealthResponse>) {
    let (status, body) = health_payload(
        state.audio.lavalink_connected(),
        state.started_at.elapsed().as_secs(),
    );
    (status, Json(body))
}

async fn list_guilds(
    State(state): State<ApiState>,
    principal: auth::Principal,
) -> Json<Vec<GuildSummary>> {
    let mut summaries = state.guild_summaries().await;
    if let auth::Principal::Session(info) = principal {
        summaries.retain(|summary| {
            summary
                .id
                .parse::<u64>()
                .is_ok_and(|guild| access::is_member(&state, guild, info.user_id))
        });
    }
    Json(summaries)
}

/// Authenticate the bearer token and expose who the caller is.
async fn require_bearer(
    State(state): State<ApiState>,
    mut request: Request<Body>,
    next: Next,
) -> Response {
    if let Some(ip) = client_ip(&request) {
        if let Err(retry) = state.limits.check_ip(&ip) {
            return rate_limited(retry);
        }
    }
    // The login exchange is the entry point: it carries a Discord code that
    // only this bot's OAuth app can redeem, so it needs no bearer yet.
    if request.uri().path() == "/api/v1/auth/discord" {
        return next.run(request).await;
    }
    let principal = match auth::bearer(request.headers()) {
        Some(presented) if constant_time_eq(state.token.as_bytes(), presented.as_bytes()) => {
            Some(auth::Principal::Owner)
        }
        Some(presented) => state
            .sessions
            .validate(presented)
            .map(auth::Principal::Session),
        None => None,
    };
    let Some(principal) = principal else {
        let mut response = problem(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "Missing or invalid bearer token.",
        );
        response
            .headers_mut()
            .insert(header::WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
        return response;
    };
    let principal_key = match &principal {
        auth::Principal::Owner => "owner".to_owned(),
        auth::Principal::Session(info) => format!("user:{}", info.user_id),
    };
    if let Err(retry) = state.limits.check_token(&principal_key) {
        return rate_limited(retry);
    }
    if let auth::Principal::Session(info) = &principal {
        let scope = access::scope_of(request.uri().path(), request.uri().query());
        if let Err(response) = access::authorize(&state, info.clone(), &scope) {
            return *response;
        }
    }
    request.extensions_mut().insert(principal);
    next.run(request).await
}

/// Client address used for rate limiting.
///
/// Behind the loopback reverse proxy the peer is 127.0.0.1, so its
/// `X-Forwarded-For` is trusted only in that case. A trusted proxy appends
/// the address it saw to the end of the chain, so the last entry is the real
/// client; the earlier ones are whatever the client sent and can be forged.
fn client_ip(request: &Request<Body>) -> Option<String> {
    let peer = request
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|info| info.0)?;
    if peer.ip().is_loopback() {
        if let Some(last) = request
            .headers()
            .get("x-forwarded-for")
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.split(',').next_back())
            .map(str::trim)
            .filter(|ip| !ip.is_empty())
        {
            return Some(last.to_owned());
        }
    }
    Some(peer.ip().to_string())
}

/// Emit one audit line: action and outcome only, never ids or tokens.
pub(crate) fn audit(action: &'static str, outcome: &'static str) {
    tracing::info!(audit = true, action, outcome, "audit");
}

/// 429 response with the seconds to wait.
fn rate_limited(retry_after: u64) -> Response {
    let mut response = problem(
        StatusCode::TOO_MANY_REQUESTS,
        "rate_limited",
        "Too many requests: wait and retry.",
    );
    let value = HeaderValue::from_str(&retry_after.to_string())
        .unwrap_or_else(|_| HeaderValue::from_static("60"));
    response.headers_mut().insert(header::RETRY_AFTER, value);
    response
}

/// Compare byte slices without exiting at the first mismatch.
fn constant_time_eq(expected: &[u8], presented: &[u8]) -> bool {
    if expected.len() != presented.len() {
        return false;
    }
    let mut difference = 0u8;
    for (expected, presented) in expected.iter().zip(presented) {
        difference |= expected ^ presented;
    }
    difference == 0
}

pub(crate) fn problem(status: StatusCode, code: &'static str, message: &'static str) -> Response {
    let mut response = (status, Json(Problem { code, message })).into_response();
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/problem+json"),
    );
    response
}

async fn not_found() -> Response {
    problem(
        StatusCode::NOT_FOUND,
        "not_found",
        "The requested endpoint does not exist.",
    )
}

/// Data directory used for the API token (see `crate::settings::data_dir`).
pub fn default_data_dir() -> PathBuf {
    PathBuf::from(crate::settings::data_dir())
}

/// Resolve the API bearer token.
///
/// Priority: an explicit value (trimmed), the token persisted in
/// `data/api_token`, or a freshly generated 32-byte token written to that file
/// with restrictive permissions. The token itself is never logged.
///
/// # Errors
///
/// Returns an error when the persisted file cannot be read or written or when
/// the secure random source fails.
pub fn resolve_token(explicit: Option<&str>, data_dir: &Path) -> std::io::Result<String> {
    if let Some(token) = explicit.map(str::trim).filter(|token| !token.is_empty()) {
        return Ok(token.to_owned());
    }

    let path = data_dir.join(API_TOKEN_FILE);
    match std::fs::read_to_string(&path) {
        Ok(text) => return stored_token(&text),
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }

    let token = generate_token()?;
    match write_token(&path, &token) {
        Ok(()) => {
            tracing::info!(path = %path.display(), "generated a new API token");
            Ok(token)
        }
        Err(error) if error.kind() == ErrorKind::AlreadyExists => {
            // A concurrent instance won the race: use the persisted token.
            stored_token(&std::fs::read_to_string(&path)?)
        }
        Err(error) => Err(error),
    }
}

fn stored_token(text: &str) -> std::io::Result<String> {
    let token = text.trim();
    if token.is_empty() {
        return Err(std::io::Error::new(
            ErrorKind::InvalidData,
            "the API token file is empty",
        ));
    }
    Ok(token.to_owned())
}

fn generate_token() -> std::io::Result<String> {
    let mut bytes = [0u8; API_TOKEN_BYTES];
    getrandom::fill(&mut bytes)
        .map_err(|error| std::io::Error::other(format!("secure random source failed: {error}")))?;
    Ok(encode_hex(&bytes))
}

fn encode_hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut output = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        output.push(char::from(DIGITS[usize::from(byte >> 4)]));
        output.push(char::from(DIGITS[usize::from(byte & 0x0f)]));
    }
    output
}

/// Create the token file exclusively, owner-readable only where supported.
fn write_token(path: &Path, token: &str) -> std::io::Result<()> {
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        std::fs::create_dir_all(parent)?;
    }

    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }

    let mut file = options.open(path)?;
    {
        use std::io::Write;
        file.write_all(token.as_bytes())?;
        file.write_all(b"\n")?;
        file.sync_all()?;
    }
    #[cfg(windows)]
    restrict_permissions(path);
    Ok(())
}

/// Drop inherited ACLs on Windows and grant the current user full control.
#[cfg(windows)]
fn restrict_permissions(path: &Path) {
    let Ok(user) = std::env::var("USERNAME") else {
        tracing::warn!("USERNAME is not set; API token file permissions are unchanged");
        return;
    };
    match std::process::Command::new("icacls")
        .arg(path)
        .arg("/inheritance:r")
        .arg("/grant:r")
        .arg(format!("{user}:F"))
        .output()
    {
        Ok(output) if output.status.success() => {}
        Ok(output) => tracing::warn!(
            path = %path.display(),
            status = %output.status,
            "icacls could not restrict API token permissions"
        ),
        Err(error) => tracing::warn!(
            path = %path.display(),
            %error,
            "could not run icacls for the API token"
        ),
    }
}

/// Handle to the API server running on its own thread.
pub struct ApiServer {
    shutdown: Option<tokio::sync::watch::Sender<bool>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl ApiServer {
    /// Bind the API address and serve on a dedicated OS thread.
    ///
    /// # Errors
    ///
    /// Returns an error when the token cannot be prepared, the address cannot
    /// be bound, or the server thread cannot be spawned.
    pub fn start(config: &AppConfig, data: &BotData) -> std::io::Result<Self> {
        let token = resolve_token(config.api_token.as_deref(), &default_data_dir())?;
        let address = SocketAddr::new(config.api_bind, config.api_port);
        let listener = std::net::TcpListener::bind(address)?;
        listener.set_nonblocking(true)?;

        let audio: Arc<dyn AudioProbe> = Arc::new(data.lavalink.clone());
        let control: Arc<dyn PlayerControl> = Arc::new(control::BotControl::new(data.clone()));
        let stores = ApiStores {
            settings: Arc::clone(&data.settings),
            playlists: Arc::clone(&data.playlists),
            sessions: Arc::new(sessions::SessionStore::load_default()),
            stats: Arc::clone(&data.stats),
        };
        let oauth: Option<Arc<dyn auth::DiscordOAuth>> =
            match (&config.oauth_client_id, &config.oauth_client_secret) {
                (Some(id), Some(secret)) => Some(Arc::new(auth::DiscordHttp::new(id, secret))),
                _ => None,
            };
        let state = ApiState::new(
            Arc::clone(&data.guild_states),
            stores,
            oauth,
            Arc::new(limits::Limits::default()),
            audio,
            control,
            token,
        );
        let shutdown = state.shutdown_sender();
        let alerts = config
            .alert_webhook_url
            .as_ref()
            .map(|webhook| alerts::AlertConfig {
                webhook: webhook.clone(),
                interval: Duration::from_secs(30),
            });
        let thread = std::thread::Builder::new()
            .name("discordbot-api".to_owned())
            .spawn(move || serve(listener, state, alerts))?;
        tracing::info!(%address, "API server started");
        Ok(Self {
            shutdown: Some(shutdown),
            thread: Some(thread),
        })
    }

    /// Ask the server to stop and wait a bounded time for its thread.
    pub fn shutdown(mut self) {
        self.stop();
    }

    fn stop(&mut self) {
        if let Some(shutdown) = self.shutdown.take() {
            // `send_replace` stores the value even before the server thread has
            // subscribed, so an immediate shutdown cannot be lost.
            shutdown.send_replace(true);
        }
        let Some(thread) = self.thread.take() else {
            return;
        };

        let deadline = Instant::now() + SHUTDOWN_GRACE;
        while !thread.is_finished() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        if thread.is_finished() {
            if thread.join().is_err() {
                tracing::warn!("API server thread panicked");
            }
        } else {
            tracing::warn!("API server did not stop in time; detaching its thread");
        }
    }
}

impl Drop for ApiServer {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Thread entry point: owns the multi-thread runtime for the API.
fn serve(listener: std::net::TcpListener, state: ApiState, alerts: Option<alerts::AlertConfig>) {
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .thread_name("discordbot-api-worker")
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            tracing::error!(%error, "failed to build the API runtime");
            return;
        }
    };

    runtime.block_on(async move {
        let listener = match tokio::net::TcpListener::from_std(listener) {
            Ok(listener) => listener,
            Err(error) => {
                tracing::error!(%error, "failed to adopt the API listener");
                return;
            }
        };
        // Subscribe before the state moves into the router. Checking the
        // current value first closes the race with a shutdown sent early.
        let mut shutdown = state.shutdown.subscribe();
        let audio = Arc::clone(&state.audio);
        let app = router(state);
        if let Some(alerts) = alerts {
            tokio::spawn(alerts::monitor(audio, alerts));
        }
        if let Err(error) = axum::serve(
            listener,
            app.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .with_graceful_shutdown(async move {
            loop {
                if *shutdown.borrow() {
                    break;
                }
                if shutdown.changed().await.is_err() {
                    break;
                }
            }
        })
        .await
        {
            tracing::error!(%error, "API server failed");
        }
    });
}

#[cfg(test)]
mod tests {
    use super::{
        client_ip, constant_time_eq, encode_hex, health_payload, resolve_token, router, ApiState,
        ApiStores, AudioProbe, GuildPlayback, PlaybackFuture, API_TOKEN_BYTES, API_TOKEN_FILE,
    };
    use std::sync::Arc;

    use axum::body::{to_bytes, Body};
    use axum::http::{header, Method, Request, StatusCode};
    use axum::response::Response;
    use serde_json::Value;
    use std::sync::atomic::{AtomicU64, Ordering};
    use tower::ServiceExt;

    use crate::api::auth::{DiscordOAuth, DiscordUser, OAuthFuture};
    use crate::api::control::{
        ActionResponse, ApiError, ControlFuture, JumpOutcome, PlayOutcome, PlayerControl,
        PlayerDto, QueueEntryDto, RadioOutcome, RemovedOutcome, SeekOutcome, ShuffleOutcome,
        VolumeOutcome,
    };
    use crate::api::limits::Limits;
    use crate::api::sessions::SessionStore;
    use crate::playlists::PlaylistsStore;
    use crate::settings::SettingsStore;
    use crate::state::GuildStateRegistry;

    /// Unique suffix so parallel tests never share a settings file.
    static NEXT_STORE_DIR: AtomicU64 = AtomicU64::new(0);

    struct StubAudio {
        connected: bool,
        playback: GuildPlayback,
    }

    impl AudioProbe for StubAudio {
        fn lavalink_connected(&self) -> bool {
            self.connected
        }

        fn guild_playback(&self, _guild_id: u64) -> PlaybackFuture<'_> {
            let playback = self.playback;
            Box::pin(async move { playback })
        }
    }

    #[derive(Clone)]
    struct StubControl {
        player: Result<PlayerDto, ApiError>,
        guilds: Vec<u64>,
        play: Result<PlayOutcome, ApiError>,
        action: Result<ActionResponse, ApiError>,
        seek: Result<SeekOutcome, ApiError>,
        volume: Result<VolumeOutcome, ApiError>,
        queue: Result<Vec<QueueEntryDto>, ApiError>,
        removed: Result<RemovedOutcome, ApiError>,
        jump: Result<JumpOutcome, ApiError>,
        shuffle: Result<ShuffleOutcome, ApiError>,
        radio: Result<RadioOutcome, ApiError>,
    }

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

    impl Default for StubControl {
        fn default() -> Self {
            Self {
                player: Ok(sample_player()),
                guilds: Vec::new(),
                play: Ok(PlayOutcome {
                    started: false,
                    queued: 1,
                }),
                action: Ok(ActionResponse::OK),
                seek: Ok(SeekOutcome { position_ms: 0 }),
                volume: Ok(VolumeOutcome { volume: 100 }),
                queue: Ok(Vec::new()),
                removed: Ok(RemovedOutcome { index: 1 }),
                jump: Ok(JumpOutcome {
                    title: "A Track".to_owned(),
                }),
                shuffle: Ok(ShuffleOutcome { shuffled: 0 }),
                radio: Ok(RadioOutcome {
                    station: "kexp".to_owned(),
                    name: "KEXP".to_owned(),
                    started: false,
                    queued: 1,
                }),
            }
        }
    }

    impl PlayerControl for StubControl {
        fn player(&self, _guild_id: u64) -> ControlFuture<'_, PlayerDto> {
            let result = self.player.clone();
            Box::pin(async move { result })
        }

        fn guilds_with_player(&self) -> ControlFuture<'_, Vec<u64>> {
            let guilds = self.guilds.clone();
            Box::pin(async move { Ok(guilds) })
        }

        fn play(&self, _guild_id: u64, _query: &str) -> ControlFuture<'_, PlayOutcome> {
            let result = self.play;
            Box::pin(async move { result })
        }

        fn set_paused(&self, _guild_id: u64, _paused: bool) -> ControlFuture<'_, ActionResponse> {
            let result = self.action;
            Box::pin(async move { result })
        }

        fn skip(&self, _guild_id: u64) -> ControlFuture<'_, ActionResponse> {
            let result = self.action;
            Box::pin(async move { result })
        }

        fn stop(&self, _guild_id: u64) -> ControlFuture<'_, ActionResponse> {
            let result = self.action;
            Box::pin(async move { result })
        }

        fn seek(&self, _guild_id: u64, _position: &str) -> ControlFuture<'_, SeekOutcome> {
            let result = self.seek;
            Box::pin(async move { result })
        }

        fn volume(&self, _guild_id: u64, volume: u16) -> ControlFuture<'_, VolumeOutcome> {
            let result = self.volume.map(|_| VolumeOutcome { volume });
            Box::pin(async move { result })
        }

        fn queue(&self, _guild_id: u64) -> ControlFuture<'_, Vec<QueueEntryDto>> {
            let result = self.queue.clone();
            Box::pin(async move { result })
        }

        fn queue_remove(&self, _guild_id: u64, _index: usize) -> ControlFuture<'_, RemovedOutcome> {
            let result = self.removed;
            Box::pin(async move { result })
        }

        fn queue_jump(&self, _guild_id: u64, _index: usize) -> ControlFuture<'_, JumpOutcome> {
            let result = self.jump.clone();
            Box::pin(async move { result })
        }

        fn queue_shuffle(&self, _guild_id: u64) -> ControlFuture<'_, ShuffleOutcome> {
            let result = self.shuffle;
            Box::pin(async move { result })
        }

        fn radio(&self, _guild_id: u64, _station: &str) -> ControlFuture<'_, RadioOutcome> {
            let result = self.radio.clone();
            Box::pin(async move { result })
        }
    }

    const TOKEN: &str = "test-api-token";

    fn state(registry: GuildStateRegistry, playback: GuildPlayback) -> ApiState {
        state_with(registry, playback, StubControl::default())
    }

    fn state_with(
        registry: GuildStateRegistry,
        playback: GuildPlayback,
        control: StubControl,
    ) -> ApiState {
        let dir = std::env::temp_dir().join(format!(
            "discordbot-api-sessions-{}-{}",
            std::process::id(),
            NEXT_STORE_DIR.fetch_add(1, Ordering::Relaxed)
        ));
        build_state(
            registry,
            playback,
            control,
            Arc::new(SessionStore::load(dir.join("api_sessions.json"))),
            None,
        )
    }

    fn build_state(
        registry: GuildStateRegistry,
        playback: GuildPlayback,
        control: StubControl,
        sessions: Arc<SessionStore>,
        oauth: Option<Arc<dyn DiscordOAuth>>,
    ) -> ApiState {
        let dir = std::env::temp_dir().join(format!(
            "discordbot-api-{}-{}",
            std::process::id(),
            NEXT_STORE_DIR.fetch_add(1, Ordering::Relaxed)
        ));
        ApiState::new(
            Arc::new(registry),
            ApiStores {
                settings: Arc::new(SettingsStore::load(dir.join("settings.json"))),
                playlists: Arc::new(PlaylistsStore::load(dir.join("playlists.json"))),
                sessions,
                stats: Arc::new(crate::stats::StatsStore::load(dir.join("stats.json"))),
            },
            oauth,
            Arc::new(Limits::default()),
            Arc::new(StubAudio {
                connected: true,
                playback,
            }),
            Arc::new(control),
            TOKEN,
        )
    }

    struct StubOAuth;

    impl DiscordOAuth for StubOAuth {
        fn exchange(&self, code: &str, _redirect_uri: &str) -> OAuthFuture<'_> {
            let result = if code == "good-code" {
                Ok(DiscordUser {
                    id: 42,
                    username: Some("stub-user".to_owned()),
                    global_name: Some("Stub User".to_owned()),
                })
            } else {
                Err(ApiError::OAuthRejected)
            };
            Box::pin(async move { result })
        }
    }

    fn bearer() -> String {
        format!("Bearer {TOKEN}")
    }

    async fn send(
        app: axum::Router,
        method: Method,
        path: &str,
        authorization: Option<&str>,
        body: Option<&str>,
        extra: &[(&str, &str)],
    ) -> Response {
        let mut builder = Request::builder().method(method).uri(path);
        if let Some(value) = authorization {
            builder = builder.header(header::AUTHORIZATION, value);
        }
        let payload = match body {
            Some(json) => {
                builder = builder.header(header::CONTENT_TYPE, "application/json");
                Body::from(json.to_owned())
            }
            None => Body::empty(),
        };
        for (name, value) in extra {
            builder = builder.header(*name, *value);
        }
        app.oneshot(builder.body(payload).expect("valid request"))
            .await
            .expect("router is infallible")
    }

    async fn json_of(response: Response) -> (StatusCode, Option<String>, Value) {
        let status = response.status();
        let content_type = response
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
        let bytes = to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("body can be read");
        let body = if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes).expect("JSON body")
        };
        (status, content_type, body)
    }

    async fn call(
        app: axum::Router,
        path: &str,
        authorization: Option<&str>,
    ) -> (StatusCode, Option<String>, Value) {
        let response = send(app, Method::GET, path, authorization, None, &[]).await;
        json_of(response).await
    }

    async fn call_with(
        app: axum::Router,
        method: Method,
        path: &str,
        authorization: Option<&str>,
        body: Option<&str>,
    ) -> (StatusCode, Option<String>, Value) {
        let response = send(app, method, path, authorization, body, &[]).await;
        json_of(response).await
    }

    #[tokio::test]
    async fn status_rejects_missing_or_wrong_credentials() {
        for authorization in [None, Some("Bearer wrong-token"), Some("Basic dGVzdA==")] {
            let (status, content_type, body) = call(
                router(state(
                    GuildStateRegistry::default(),
                    GuildPlayback::default(),
                )),
                "/api/v1/status",
                authorization,
            )
            .await;
            assert_eq!(status, StatusCode::UNAUTHORIZED, "{authorization:?}");
            assert_eq!(content_type.as_deref(), Some("application/problem+json"));
            assert_eq!(body["code"], "unauthorized");
            assert!(body["message"].is_string());
        }
    }

    #[tokio::test]
    async fn status_reports_the_bot_state() {
        let authorization = bearer();
        let (status, content_type, body) = call(
            router(state(
                GuildStateRegistry::default(),
                GuildPlayback::default(),
            )),
            "/api/v1/status",
            Some(&authorization),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(content_type.as_deref(), Some("application/json"));
        assert_eq!(body["version"], env!("CARGO_PKG_VERSION"));
        assert!(body["uptime_secs"].as_u64().is_some());
        assert_eq!(body["guilds"], 0);
        assert_eq!(body["lavalink_connected"], true);
    }

    #[tokio::test]
    async fn guilds_lists_registry_sessions() {
        let registry = GuildStateRegistry::default();
        registry.session(42);
        let authorization = bearer();
        let (status, _, body) = call(
            router(state(
                registry,
                GuildPlayback {
                    queued: 3,
                    playing: true,
                },
            )),
            "/api/v1/guilds",
            Some(&authorization),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body.as_array().expect("array").len(), 1);
        assert_eq!(body[0]["id"], "42");
        assert_eq!(body[0]["name"], Value::Null);
        assert_eq!(body[0]["queued"], 3);
        assert_eq!(body[0]["playing"], true);
    }

    #[tokio::test]
    async fn unknown_routes_return_json_not_found() {
        let (status, content_type, body) = call(
            router(state(
                GuildStateRegistry::default(),
                GuildPlayback::default(),
            )),
            "/api/v1/missing",
            None,
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(content_type.as_deref(), Some("application/problem+json"));
        assert_eq!(body["code"], "not_found");
    }

    #[tokio::test]
    async fn new_routes_require_bearer_authentication() {
        let cases = [
            (Method::GET, "/api/v1/guilds/1/player", None),
            (
                Method::POST,
                "/api/v1/guilds/1/player/play",
                Some("{\"query\":\"x\"}"),
            ),
            (Method::POST, "/api/v1/guilds/1/player/pause", None),
            (Method::POST, "/api/v1/guilds/1/player/resume", None),
            (Method::POST, "/api/v1/guilds/1/player/skip", None),
            (Method::POST, "/api/v1/guilds/1/player/stop", None),
            (
                Method::POST,
                "/api/v1/guilds/1/player/seek",
                Some("{\"position\":\"+5\"}"),
            ),
            (
                Method::PUT,
                "/api/v1/guilds/1/player/volume",
                Some("{\"volume\":50}"),
            ),
            (Method::GET, "/api/v1/guilds/1/queue", None),
            (
                Method::POST,
                "/api/v1/guilds/1/queue",
                Some("{\"query\":\"x\"}"),
            ),
            (Method::DELETE, "/api/v1/guilds/1/queue/1", None),
            (Method::POST, "/api/v1/guilds/1/queue/1/jump", None),
            (Method::POST, "/api/v1/guilds/1/queue/shuffle", None),
            (Method::GET, "/api/v1/radio/stations", None),
            (
                Method::POST,
                "/api/v1/guilds/1/radio",
                Some("{\"station\":\"kexp\"}"),
            ),
            (Method::GET, "/api/v1/guilds/1/settings", None),
            (Method::PUT, "/api/v1/guilds/1/settings", Some("{}")),
            (Method::GET, "/api/v1/guilds/1/history", None),
            (Method::GET, "/api/v1/users/1/stats", None),
            (Method::GET, "/api/v1/users/1/playlists", None),
            (
                Method::POST,
                "/api/v1/users/1/playlists",
                Some("{\"name\":\"mix\",\"guild_id\":\"1\"}"),
            ),
            (Method::GET, "/api/v1/users/1/playlists/mix", None),
            (Method::DELETE, "/api/v1/users/1/playlists/mix", None),
            (Method::GET, "/api/v1/health", None),
            (Method::GET, "/api/v1/auth/me", None),
            (Method::POST, "/api/v1/auth/logout", None),
            (
                Method::POST,
                "/api/v1/auth/revoke",
                Some("{\"user_id\":\"1\"}"),
            ),
            (Method::GET, "/api/v1/events", None),
        ];
        for (method, path, body) in cases {
            let (status, content_type, payload) = call_with(
                router(state(
                    GuildStateRegistry::default(),
                    GuildPlayback::default(),
                )),
                method,
                path,
                None,
                body,
            )
            .await;
            assert_eq!(status, StatusCode::UNAUTHORIZED, "{path}");
            assert_eq!(content_type.as_deref(), Some("application/problem+json"));
            assert_eq!(payload["code"], "unauthorized", "{path}");
        }
    }

    #[tokio::test]
    async fn player_route_returns_the_control_dto() {
        let authorization = bearer();
        let (status, content_type, body) = call(
            router(state(
                GuildStateRegistry::default(),
                GuildPlayback::default(),
            )),
            "/api/v1/guilds/42/player",
            Some(&authorization),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(content_type.as_deref(), Some("application/json"));
        assert_eq!(body["title"], "A Track");
        assert_eq!(body["length_ms"], 4000);
        assert_eq!(body["queued"], 2);
    }

    #[tokio::test]
    async fn play_route_reports_the_outcome() {
        let authorization = bearer();
        let (status, _, body) = call_with(
            router(state(
                GuildStateRegistry::default(),
                GuildPlayback::default(),
            )),
            Method::POST,
            "/api/v1/guilds/1/player/play",
            Some(&authorization),
            Some("{\"query\":\"jazz\"}"),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["started"], false);
        assert_eq!(body["queued"], 1);
    }

    #[tokio::test]
    async fn play_without_a_player_explains_the_join_command() {
        let control = StubControl {
            play: Err(ApiError::NoPlayer),
            ..StubControl::default()
        };
        let authorization = bearer();
        let (status, content_type, body) = call_with(
            router(state_with(
                GuildStateRegistry::default(),
                GuildPlayback::default(),
                control,
            )),
            Method::POST,
            "/api/v1/guilds/1/player/play",
            Some(&authorization),
            Some("{\"query\":\"jazz\"}"),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(content_type.as_deref(), Some("application/problem+json"));
        assert_eq!(body["code"], "no_player");
        assert!(body["message"].as_str().expect("message").contains("/join"));
    }

    #[tokio::test]
    async fn control_errors_become_problem_json() {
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
        for (error, expected_status, code) in cases {
            let control = StubControl {
                player: Err(error),
                ..StubControl::default()
            };
            let authorization = bearer();
            let (status, content_type, body) = call(
                router(state_with(
                    GuildStateRegistry::default(),
                    GuildPlayback::default(),
                    control,
                )),
                "/api/v1/guilds/1/player",
                Some(&authorization),
            )
            .await;
            assert_eq!(status, expected_status, "{code}");
            assert_eq!(content_type.as_deref(), Some("application/problem+json"));
            assert_eq!(body["code"], code);
            assert!(body["message"].is_string(), "{code}");
        }
    }

    #[tokio::test]
    async fn malformed_bodies_return_problem_json() {
        let cases = [
            (
                Method::POST,
                "/api/v1/guilds/1/player/play",
                "not-json",
                "invalid_query",
            ),
            (
                Method::POST,
                "/api/v1/guilds/1/player/seek",
                "{\"position\":5}",
                "invalid_seek",
            ),
            (
                Method::PUT,
                "/api/v1/guilds/1/player/volume",
                "{\"volume\":\"loud\"}",
                "invalid_volume",
            ),
            (
                Method::POST,
                "/api/v1/guilds/1/radio",
                "{\"station\":7}",
                "invalid_station",
            ),
            (
                Method::POST,
                "/api/v1/guilds/1/queue",
                "{}",
                "invalid_query",
            ),
        ];
        for (method, path, body, code) in cases {
            let authorization = bearer();
            let (status, content_type, payload) = call_with(
                router(state(
                    GuildStateRegistry::default(),
                    GuildPlayback::default(),
                )),
                method,
                path,
                Some(&authorization),
                Some(body),
            )
            .await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{path}");
            assert_eq!(content_type.as_deref(), Some("application/problem+json"));
            assert_eq!(payload["code"], code, "{path}");
        }
    }

    #[tokio::test]
    async fn volume_is_bounded_to_the_bot_range() {
        let app = router(state(
            GuildStateRegistry::default(),
            GuildPlayback::default(),
        ));
        for volume in [0, 100, 150] {
            let authorization = bearer();
            let (status, _, body) = call_with(
                app.clone(),
                Method::PUT,
                "/api/v1/guilds/1/player/volume",
                Some(&authorization),
                Some(&format!("{{\"volume\":{volume}}}")),
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{volume}");
            assert_eq!(body["volume"], volume);
        }

        let authorization = bearer();
        let (status, _, body) = call_with(
            app,
            Method::PUT,
            "/api/v1/guilds/1/player/volume",
            Some(&authorization),
            Some("{\"volume\":151}"),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(body["code"], "invalid_volume");
    }

    #[tokio::test]
    async fn queue_indices_are_validated_before_and_after_the_control() {
        let app = router(state(
            GuildStateRegistry::default(),
            GuildPlayback::default(),
        ));
        let authorization = bearer();
        for path in ["/api/v1/guilds/1/queue/0", "/api/v1/guilds/1/queue/abc"] {
            let (status, content_type, body) = call_with(
                app.clone(),
                Method::DELETE,
                path,
                Some(&authorization),
                None,
            )
            .await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{path}");
            assert_eq!(content_type.as_deref(), Some("application/problem+json"));
            assert_eq!(body["code"], "invalid_index");
        }

        let control = StubControl {
            removed: Err(ApiError::InvalidIndex),
            ..StubControl::default()
        };
        let (status, _, body) = call_with(
            router(state_with(
                GuildStateRegistry::default(),
                GuildPlayback::default(),
                control,
            )),
            Method::DELETE,
            "/api/v1/guilds/1/queue/9",
            Some(&authorization),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(body["code"], "invalid_index");

        let (status, _, body) = call_with(
            app,
            Method::DELETE,
            "/api/v1/guilds/1/queue/1",
            Some(&authorization),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["index"], 1);
    }

    #[tokio::test]
    async fn queue_route_lists_entries() {
        let control = StubControl {
            queue: Ok(vec![QueueEntryDto {
                index: 1,
                title: "Song".to_owned(),
                author: "Artist".to_owned(),
                uri: "https://example.com/song".to_owned(),
                duration_ms: Some(1000),
                requester: "listener".to_owned(),
            }]),
            ..StubControl::default()
        };
        let authorization = bearer();
        let (status, _, body) = call(
            router(state_with(
                GuildStateRegistry::default(),
                GuildPlayback::default(),
                control,
            )),
            "/api/v1/guilds/1/queue",
            Some(&authorization),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body[0]["index"], 1);
        assert_eq!(body[0]["title"], "Song");
        assert_eq!(body[0]["duration_ms"], 1000);
    }

    #[tokio::test]
    async fn radio_routes_list_and_play_stations() {
        let authorization = bearer();
        let (status, _, body) = call(
            router(state(
                GuildStateRegistry::default(),
                GuildPlayback::default(),
            )),
            "/api/v1/radio/stations",
            Some(&authorization),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let stations = body.as_array().expect("array");
        assert_eq!(
            stations.len(),
            crate::audio::radio::STATIONS.len() + crate::audio::radio::extras().len()
        );
        assert_eq!(stations[0]["id"], "paradise");
        assert!(stations[0]["name"].is_string());
        assert!(stations[0]["genre"].is_string());

        let (status, _, body) = call_with(
            router(state(
                GuildStateRegistry::default(),
                GuildPlayback::default(),
            )),
            Method::POST,
            "/api/v1/guilds/1/radio",
            Some(&authorization),
            Some("{\"station\":\"kexp\"}"),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["station"], "kexp");
        assert_eq!(body["name"], "KEXP");
    }

    fn temp_dir(label: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("discordbot-api-{label}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn generated_tokens_are_random_hex() {
        let dir = temp_dir("token");
        let first = resolve_token(None, &dir).expect("token generated");
        let second = resolve_token(None, &dir).expect("token reloaded");
        assert_eq!(first, second);
        assert_eq!(first.len(), API_TOKEN_BYTES * 2);
        assert!(first.chars().all(|c| c.is_ascii_hexdigit()));
        assert!(dir.join(API_TOKEN_FILE).exists());

        let other_dir = temp_dir("token-other");
        let other = resolve_token(None, &other_dir).expect("token generated");
        assert_ne!(first, other);

        assert_eq!(
            resolve_token(Some("  explicit  "), &dir).expect("explicit token"),
            "explicit"
        );

        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&other_dir);
    }

    #[cfg(unix)]
    #[test]
    fn token_file_is_private_on_unix() {
        use std::os::unix::fs::PermissionsExt;

        let dir = temp_dir("token-mode");
        resolve_token(None, &dir).expect("token generated");
        let mode = std::fs::metadata(dir.join(API_TOKEN_FILE))
            .expect("token file")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn constant_time_comparison_matches_exact_equality() {
        assert!(constant_time_eq(b"abc", b"abc"));
        assert!(!constant_time_eq(b"abc", b"abd"));
        assert!(!constant_time_eq(b"abc", b"ab"));
        assert!(!constant_time_eq(b"", b"a"));
        assert!(constant_time_eq(b"", b""));
    }

    #[test]
    fn hex_encoding_is_lowercase_and_padded() {
        assert_eq!(encode_hex(&[0x00, 0x0f, 0xa5, 0xff]), "000fa5ff");
    }

    fn sample_queue() -> Vec<QueueEntryDto> {
        vec![QueueEntryDto {
            index: 1,
            title: "A Track".to_owned(),
            author: "An Artist".to_owned(),
            uri: "https://example.com/track".to_owned(),
            duration_ms: Some(1000),
            requester: "listener".to_owned(),
        }]
    }

    #[tokio::test]
    async fn settings_round_trip_through_the_store() {
        let app = router(state(
            GuildStateRegistry::default(),
            GuildPlayback::default(),
        ));
        let authorization = bearer();
        let (status, _, body) = call(
            app.clone(),
            "/api/v1/guilds/7/settings",
            Some(&authorization),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["volume"], 100);
        assert_eq!(body["loop_mode"], "off");
        assert_eq!(body["dj_role"], Value::Null);

        let (status, _, body) = call_with(
            app,
            Method::PUT,
            "/api/v1/guilds/7/settings",
            Some(&authorization),
            Some(
                "{\"volume\":80,\"loop_mode\":\"queue\",\"dj_role\":\"42\",\"locale\":\"en\",\"autoplay\":true}",
            ),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["volume"], 80);
        assert_eq!(body["loop_mode"], "queue");
        assert_eq!(body["dj_role"], "42");
        assert_eq!(body["locale"], "en");
        assert_eq!(body["autoplay"], true);
        assert_eq!(body["mode_247"], false);
    }

    #[tokio::test]
    async fn rejected_settings_leave_no_partial_change() {
        let app = router(state(
            GuildStateRegistry::default(),
            GuildPlayback::default(),
        ));
        let authorization = bearer();
        let (status, _, body) = call_with(
            app.clone(),
            Method::PUT,
            "/api/v1/guilds/9/settings",
            Some(&authorization),
            Some("{\"dj_role\":\"12\",\"volume\":999}"),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(body["code"], "invalid_volume");

        let (_, _, body) = call(app, "/api/v1/guilds/9/settings", Some(&authorization)).await;
        assert_eq!(body["volume"], 100);
        assert_eq!(body["dj_role"], Value::Null);
    }

    #[tokio::test]
    async fn history_reads_the_bounded_session_state() {
        let registry = GuildStateRegistry::default();
        let session = registry.session(5);
        {
            let mut details = session.details.lock().await;
            details.remember_track("First".to_owned());
            details.remember_track("Second".to_owned());
        }
        let app = router(state(registry, GuildPlayback::default()));
        let (status, _, body) = call(app, "/api/v1/guilds/5/history", Some(&bearer())).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body.as_array().expect("array").len(), 2);
        assert_eq!(body[0]["index"], 1);
        assert_eq!(body[0]["title"], "Second");
        assert_eq!(body[1]["title"], "First");
    }

    #[tokio::test]
    async fn playlists_round_trip_through_the_store() {
        let control = StubControl {
            queue: Ok(sample_queue()),
            ..StubControl::default()
        };
        let app = router(state_with(
            GuildStateRegistry::default(),
            GuildPlayback::default(),
            control,
        ));
        let authorization = bearer();

        let (status, _, body) = call_with(
            app.clone(),
            Method::POST,
            "/api/v1/users/3/playlists",
            Some(&authorization),
            Some("{\"name\":\"Mix\",\"guild_id\":\"1\"}"),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["name"], "mix");
        assert_eq!(body["tracks"], 1);

        let (status, _, body) = call(
            app.clone(),
            "/api/v1/users/3/playlists",
            Some(&authorization),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body, serde_json::json!(["mix"]));

        let (status, _, body) = call(
            app.clone(),
            "/api/v1/users/3/playlists/mix",
            Some(&authorization),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["name"], "mix");
        assert_eq!(body["tracks"][0]["title"], "A Track");
        assert_eq!(body["tracks"][0]["uri"], "https://example.com/track");

        let (status, _, _) = call_with(
            app.clone(),
            Method::DELETE,
            "/api/v1/users/3/playlists/mix",
            Some(&authorization),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::NO_CONTENT);

        let (status, _, body) =
            call(app, "/api/v1/users/3/playlists/mix", Some(&authorization)).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(body["code"], "playlist_not_found");
    }

    #[tokio::test]
    async fn saving_an_empty_queue_is_rejected() {
        let app = router(state(
            GuildStateRegistry::default(),
            GuildPlayback::default(),
        ));
        let (status, _, body) = call_with(
            app,
            Method::POST,
            "/api/v1/users/3/playlists",
            Some(&bearer()),
            Some("{\"name\":\"Mix\",\"guild_id\":\"1\"}"),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(body["code"], "empty_playlist");
    }

    fn temp_sessions(label: &str) -> Arc<SessionStore> {
        let dir = std::env::temp_dir().join(format!(
            "discordbot-api-{label}-{}-{}",
            std::process::id(),
            NEXT_STORE_DIR.fetch_add(1, Ordering::Relaxed)
        ));
        Arc::new(SessionStore::load(dir.join("api_sessions.json")))
    }

    #[tokio::test]
    async fn owner_token_reports_owner_identity() {
        let (status, _, body) = call(
            router(state(
                GuildStateRegistry::default(),
                GuildPlayback::default(),
            )),
            "/api/v1/auth/me",
            Some(&bearer()),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["owner"], true);
        assert_eq!(body["user_id"], Value::Null);
        assert_eq!(body["expires_at"], Value::Null);
    }

    #[tokio::test]
    async fn remote_sessions_authenticate_and_logout() {
        let sessions = temp_sessions("session-auth");
        let app = router(build_state(
            GuildStateRegistry::default(),
            GuildPlayback::default(),
            StubControl::default(),
            Arc::clone(&sessions),
            None,
        ));
        let (token, _) = sessions.create(77, 60).expect("session");
        let authorization = format!("Bearer {token}");

        let (status, _, body) = call(app.clone(), "/api/v1/auth/me", Some(&authorization)).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["owner"], false);
        assert_eq!(body["user_id"], "77");
        assert!(body["expires_at"].as_u64().is_some());

        let (status, _, body) = call_with(
            app.clone(),
            Method::POST,
            "/api/v1/auth/logout",
            Some(&authorization),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["revoked"], true);

        let (status, _, body) = call(app, "/api/v1/auth/me", Some(&authorization)).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert_eq!(body["code"], "unauthorized");
    }

    #[tokio::test]
    async fn discord_login_is_reachable_without_a_token() {
        let body =
            serde_json::json!({"code": "x", "redirect_uri": "http://127.0.0.1:1/cb"}).to_string();
        let (status, content_type, response) = call_with(
            router(state(
                GuildStateRegistry::default(),
                GuildPlayback::default(),
            )),
            Method::POST,
            "/api/v1/auth/discord",
            None,
            Some(&body),
        )
        .await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(content_type.as_deref(), Some("application/problem+json"));
        assert_eq!(response["code"], "oauth_disabled");
    }

    #[tokio::test]
    async fn discord_login_requires_oauth_configuration() {
        let body =
            serde_json::json!({"code": "x", "redirect_uri": "http://127.0.0.1:1/cb"}).to_string();
        let (status, _, response) = call_with(
            router(state(
                GuildStateRegistry::default(),
                GuildPlayback::default(),
            )),
            Method::POST,
            "/api/v1/auth/discord",
            Some(&bearer()),
            Some(&body),
        )
        .await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(response["code"], "oauth_disabled");
    }

    #[tokio::test]
    async fn discord_login_issues_a_session() {
        let sessions = temp_sessions("session-login");
        let app = router(build_state(
            GuildStateRegistry::default(),
            GuildPlayback::default(),
            StubControl::default(),
            Arc::clone(&sessions),
            Some(Arc::new(StubOAuth)),
        ));
        let body =
            serde_json::json!({"code": "good-code", "redirect_uri": "http://127.0.0.1:1/cb"})
                .to_string();
        let (status, _, response) = call_with(
            app.clone(),
            Method::POST,
            "/api/v1/auth/discord",
            Some(&bearer()),
            Some(&body),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(response["user_id"], "42");
        assert_eq!(response["username"], "stub-user");
        assert_eq!(response["global_name"], "Stub User");
        let session = response["token"]
            .as_str()
            .expect("session token")
            .to_owned();

        let (status, _, me) =
            call(app, "/api/v1/auth/me", Some(&format!("Bearer {session}"))).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(me["user_id"], "42");
        assert_eq!(me["username"], "stub-user");
        assert_eq!(me["global_name"], "Stub User");
    }

    #[tokio::test]
    async fn only_the_owner_can_revoke_sessions() {
        let sessions = temp_sessions("session-revoke");
        let app = router(build_state(
            GuildStateRegistry::default(),
            GuildPlayback::default(),
            StubControl::default(),
            Arc::clone(&sessions),
            None,
        ));
        let (token, _) = sessions.create(55, 60).expect("session");
        let body = serde_json::json!({"user_id": "55"}).to_string();
        let (status, _, response) = call_with(
            app.clone(),
            Method::POST,
            "/api/v1/auth/revoke",
            Some(&format!("Bearer {token}")),
            Some(&body),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(response["code"], "forbidden");

        let (status, _, response) = call_with(
            app,
            Method::POST,
            "/api/v1/auth/revoke",
            Some(&bearer()),
            Some(&body),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(response["revoked"], 1);
    }

    #[tokio::test]
    async fn sessions_are_limited_to_their_own_scope() {
        let sessions = temp_sessions("session-scope");
        let registry = GuildStateRegistry::default();
        registry.session(1);
        let app = router(build_state(
            registry,
            GuildPlayback::default(),
            StubControl::default(),
            Arc::clone(&sessions),
            None,
        ));
        let (token, _) = sessions.create(77, 60).expect("session");
        let authorization = format!("Bearer {token}");

        // Own user data is allowed; someone else's is not.
        let (status, _, _) = call(
            app.clone(),
            "/api/v1/users/77/playlists",
            Some(&authorization),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let (status, _, body) = call(
            app.clone(),
            "/api/v1/users/78/playlists",
            Some(&authorization),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(body["code"], "forbidden");

        // Guild routes need the Discord cache, absent in tests: never data.
        let (status, _, body) =
            call(app.clone(), "/api/v1/guilds/1/player", Some(&authorization)).await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(body["code"], "bot_not_ready");

        // The owner sees every guild; a session only the ones it can prove.
        let (status, _, body) = call(app.clone(), "/api/v1/guilds", Some(&bearer())).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body.as_array().expect("array").len(), 1);
        let (status, _, body) = call(app.clone(), "/api/v1/guilds", Some(&authorization)).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body.as_array().expect("array").len(), 0);

        // The events socket must be scoped to guilds.
        let (status, _, _) = call(app.clone(), "/api/v1/events", Some(&authorization)).await;
        assert_eq!(status, StatusCode::FORBIDDEN);

        // The owner token keeps full access.
        let (status, _, _) = call(app, "/api/v1/guilds/1/player", Some(&bearer())).await;
        assert_eq!(status, StatusCode::OK);
    }

    #[tokio::test]
    async fn session_playback_control_is_gated_before_the_backend() {
        // A remote session without guild membership/DJ role must be stopped
        // by the authorization layer, before any control reaches the
        // backend. The harness has no Discord cache runtime, so that gate
        // answers 503 `bot_not_ready` here; with a live cache the same
        // `access::authorize` path answers 403 `forbidden` for a non-member
        // or non-DJ session. Either way the stub backend (which would answer
        // 200) is never reached.
        let sessions = temp_sessions("playback-gate");
        let registry = GuildStateRegistry::default();
        registry.session(1);
        let app = router(build_state(
            registry,
            GuildPlayback::default(),
            StubControl::default(),
            Arc::clone(&sessions),
            None,
        ));
        let (token, _) = sessions.create(77, 60).expect("session");
        let authorization = format!("Bearer {token}");

        let (status, _, body) = call_with(
            app,
            Method::POST,
            "/api/v1/guilds/1/player/pause",
            Some(&authorization),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(body["code"], "bot_not_ready");
    }

    #[tokio::test]
    async fn owner_playback_control_reaches_the_backend() {
        // The owner token bypasses the session gate and reaches the control
        // layer: the stub backend answers the pause with 200.
        let (status, content_type, _) = call_with(
            router(state(
                GuildStateRegistry::default(),
                GuildPlayback::default(),
            )),
            Method::POST,
            "/api/v1/guilds/1/player/pause",
            Some(&bearer()),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(content_type.as_deref(), Some("application/json"));
    }

    #[tokio::test]
    async fn stats_are_limited_to_the_own_user() {
        let sessions = temp_sessions("stats-scope");
        let api = build_state(
            GuildStateRegistry::default(),
            GuildPlayback::default(),
            StubControl::default(),
            Arc::clone(&sessions),
            None,
        );
        let now = std::time::Instant::now();
        api.stats
            .begin(1, "77".to_owned(), "Artist A".to_owned(), 60_000, now);
        api.stats
            .finish(1, now + std::time::Duration::from_secs(30), true)
            .expect("persist");
        let app = router(api);
        let (token, _) = sessions.create(77, 60).expect("session");
        let authorization = format!("Bearer {token}");

        // No bearer: the route is protected like every other one.
        let (status, _, body) = call(app.clone(), "/api/v1/users/77/stats", None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert_eq!(body["code"], "unauthorized");

        // A session only reads its own statistics.
        let (status, _, body) =
            call(app.clone(), "/api/v1/users/78/stats", Some(&authorization)).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(body["code"], "forbidden");

        let (status, content_type, body) =
            call(app.clone(), "/api/v1/users/77/stats", Some(&authorization)).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(content_type.as_deref(), Some("application/json"));
        assert_eq!(body["tracks_played"], 1);
        assert_eq!(body["seconds_listened"], 30);
        assert_eq!(body["completed"], 1);
        assert_eq!(body["skipped"], 0);
        assert_eq!(body["streak"], 1);
        assert_eq!(body["top_artists"][0]["name"], "Artist A");
        assert_eq!(body["top_artists"][0]["plays"], 1);

        // An unknown user answers zeros, never a 404.
        let (status, _, body) = call(app.clone(), "/api/v1/users/99/stats", Some(&bearer())).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["tracks_played"], 0);
        assert_eq!(body["top_artists"], serde_json::json!([]));

        // The owner token may read anyone.
        let (status, _, body) = call(app, "/api/v1/users/77/stats", Some(&bearer())).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["tracks_played"], 1);
    }
    #[tokio::test]
    async fn rate_limits_each_bearer() {
        let mut api = state(GuildStateRegistry::default(), GuildPlayback::default());
        api.limits = Arc::new(Limits::new(2, 100, std::time::Duration::from_secs(60)));
        let app = router(api);
        for _ in 0..2 {
            let (status, _, _) = call(app.clone(), "/api/v1/status", Some(&bearer())).await;
            assert_eq!(status, StatusCode::OK);
        }
        let (status, content_type, body) = call(app, "/api/v1/status", Some(&bearer())).await;
        assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(content_type.as_deref(), Some("application/problem+json"));
        assert_eq!(body["code"], "rate_limited");
    }

    #[test]
    fn trusts_forwarded_ip_only_from_loopback() {
        use axum::extract::ConnectInfo;
        use axum::http::HeaderValue;

        let mut request = Request::builder().body(Body::empty()).expect("request");
        request
            .extensions_mut()
            .insert(ConnectInfo(std::net::SocketAddr::from((
                [203, 0, 113, 5],
                5000,
            ))));
        assert_eq!(client_ip(&request).as_deref(), Some("203.0.113.5"));

        request.headers_mut().insert(
            "x-forwarded-for",
            HeaderValue::from_static("198.51.100.7, 10.0.0.1"),
        );
        assert_eq!(client_ip(&request).as_deref(), Some("203.0.113.5"));

        request
            .extensions_mut()
            .insert(ConnectInfo(std::net::SocketAddr::from((
                [127, 0, 0, 1],
                5000,
            ))));
        // The trusted proxy appends the real client at the end; the first
        // entry is client-supplied and must not be used.
        assert_eq!(client_ip(&request).as_deref(), Some("10.0.0.1"));

        request
            .headers_mut()
            .insert("x-forwarded-for", HeaderValue::from_static("203.0.113.9"));
        assert_eq!(client_ip(&request).as_deref(), Some("203.0.113.9"));
    }

    #[test]
    fn health_reflects_the_lavalink_state() {
        let (status, body) = health_payload(true, 5);
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body.status, "ok");
        assert!(body.lavalink_connected);
        assert_eq!(body.uptime_secs, 5);

        let (status, body) = health_payload(false, 0);
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(body.status, "degraded");
        assert!(!body.lavalink_connected);
    }

    #[tokio::test]
    async fn health_route_reports_the_bot_state() {
        let (status, content_type, body) = call(
            router(state(
                GuildStateRegistry::default(),
                GuildPlayback::default(),
            )),
            "/api/v1/health",
            Some(&bearer()),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(content_type.as_deref(), Some("application/json"));
        assert_eq!(body["status"], "ok");
        assert_eq!(body["lavalink_connected"], true);
        assert!(body["uptime_secs"].as_u64().is_some());
    }
}
