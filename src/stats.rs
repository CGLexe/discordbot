//! Persistent per-user listening statistics.
//!
//! The document lives next to the guild settings, playlists and sessions and
//! follows the same rules: a small JSON file, a mutex-protected in-memory
//! cache, and atomic writes (temporary file + rename) so a crash cannot leave
//! a truncated document behind. Users and artists per user are bounded so the
//! file cannot grow without limit.
//!
//! Listening time is approximate: it comes from the last position reported by
//! the node (Lavalink stops advancing it while paused), capped at the track
//! length. When no position was reported (for example, a track shorter than
//! the update interval) it falls back to monotonic wall-clock time, where a
//! pause is not discounted.

use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};

use crate::settings::data_dir;

/// File name inside the data directory.
pub const STATS_FILE: &str = "stats.json";
/// Maximum users kept in the document; the least listened are dropped.
pub const MAX_USERS: usize = 5000;
/// Maximum artists remembered per user.
pub const MAX_ARTISTS: usize = 25;

/// Aggregated listening history for one user.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UserStats {
    /// Tracks that started and ended, including skipped ones.
    pub tracks_played: u64,
    /// Approximate seconds listened, capped at each track length.
    pub seconds_listened: u64,
    /// Tracks that ended naturally.
    pub completed: u64,
    /// Tracks with a known length that ended early.
    pub skipped: u64,
    /// Consecutive completed tracks; a skip resets it.
    pub streak: u32,
    /// Plays per artist, bounded to the most played [`MAX_ARTISTS`].
    pub artists: HashMap<String, u32>,
}

/// How one finished track counts toward the aggregate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayOutcome {
    /// The track ended naturally.
    Completed,
    /// A track with a known length ended early.
    Skipped,
    /// A track with no known length (live stream) ended early: there is
    /// nothing to complete, so the streak is kept instead of reset.
    LiveEnded,
}

/// Track that started but has not ended yet; runtime only, never persisted.
#[derive(Debug, Clone)]
struct PendingTrack {
    user: String,
    artist: String,
    /// Monotonic start, immune to wall-clock adjustments.
    started: Instant,
    duration_ms: u64,
    /// Last position reported by the node; it stops while paused.
    position_ms: Option<u64>,
}

/// Aggregation key for a requester: the stable user id when present,
/// otherwise the display name (tracks queued before ids were stored).
pub fn user_key(id: Option<&str>, name: Option<&str>) -> Option<String> {
    id.map(str::trim)
        .filter(|id| !id.is_empty())
        .or_else(|| name.map(str::trim).filter(|name| !name.is_empty()))
        .map(str::to_owned)
}

/// Fold one finished track into a user's aggregate.
pub fn apply_play(stats: &mut UserStats, artist: &str, listened_ms: u64, outcome: PlayOutcome) {
    stats.tracks_played = stats.tracks_played.saturating_add(1);
    stats.seconds_listened = stats.seconds_listened.saturating_add(listened_ms / 1000);
    match outcome {
        PlayOutcome::Completed => {
            stats.completed = stats.completed.saturating_add(1);
            stats.streak = stats.streak.saturating_add(1);
        }
        PlayOutcome::Skipped => {
            stats.skipped = stats.skipped.saturating_add(1);
            stats.streak = 0;
        }
        PlayOutcome::LiveEnded => {}
    }
    let artist = artist.trim();
    if !artist.is_empty() {
        // Make room before inserting so a new artist keeps its own plays
        // instead of being trimmed away on every increment.
        if !stats.artists.contains_key(artist) && stats.artists.len() >= MAX_ARTISTS {
            evict_least_played(&mut stats.artists);
        }
        let count = stats.artists.entry(artist.to_owned()).or_insert(0);
        *count = count.saturating_add(1);
        trim_artists(&mut stats.artists);
    }
}

/// Remove the least played artist, breaking ties by name (largest first).
fn evict_least_played(artists: &mut HashMap<String, u32>) {
    if let Some(name) = artists
        .iter()
        .min_by(|a, b| a.1.cmp(b.1).then_with(|| b.0.cmp(a.0)))
        .map(|(name, _)| name.clone())
    {
        artists.remove(&name);
    }
}

/// Keep only the most played artists, with a deterministic tie-break.
pub fn trim_artists(artists: &mut HashMap<String, u32>) {
    if artists.len() <= MAX_ARTISTS {
        return;
    }
    let mut ranked = artists
        .iter()
        .map(|(name, count)| (name.clone(), *count))
        .collect::<Vec<_>>();
    ranked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    ranked.truncate(MAX_ARTISTS);
    *artists = ranked.into_iter().collect();
}

/// Drop the least listened users until the document fits [`MAX_USERS`].
pub fn prune_users(users: &mut HashMap<String, UserStats>) {
    prune_to(users, MAX_USERS);
}

/// Drop the least listened users until at most `limit` remain.
fn prune_to(users: &mut HashMap<String, UserStats>, limit: usize) {
    if users.len() <= limit {
        return;
    }
    let mut ranked = users.keys().cloned().collect::<Vec<_>>();
    ranked.sort_by(|a, b| {
        let left = &users[a];
        let right = &users[b];
        left.seconds_listened
            .cmp(&right.seconds_listened)
            .then(left.tracks_played.cmp(&right.tracks_played))
            .then_with(|| a.cmp(b))
    });
    let excess = users.len() - limit;
    for key in ranked.into_iter().take(excess) {
        users.remove(&key);
    }
}

/// In-memory statistics cache backed by a JSON file.
#[derive(Debug)]
pub struct StatsStore {
    path: PathBuf,
    users: Mutex<HashMap<String, UserStats>>,
    /// Tracks in progress, keyed by guild: at most one write per track.
    pending: Mutex<HashMap<u64, PendingTrack>>,
    /// False when an unreadable document could not be quarantined: writing
    /// would destroy the only copy, so persistence is refused instead.
    writable: bool,
}

impl StatsStore {
    /// Load statistics from `path`, starting empty when the file is missing or invalid.
    pub fn load(path: PathBuf) -> Self {
        let mut writable = true;
        let users = match std::fs::read_to_string(&path) {
            Ok(text) => match serde_json::from_str::<Value>(&text) {
                Ok(value) => parse_users(&value),
                Err(error) => {
                    tracing::warn!(path = %path.display(), error = %error, "stats file is invalid; starting empty");
                    match quarantine(&path) {
                        Ok(backup) => tracing::warn!(
                            path = %path.display(),
                            backup = %backup.display(),
                            "unreadable stats file quarantined"
                        ),
                        Err(error) => {
                            writable = false;
                            tracing::error!(
                                path = %path.display(),
                                error = %error,
                                "could not quarantine the unreadable stats file; writes disabled"
                            );
                        }
                    }
                    HashMap::new()
                }
            },
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => HashMap::new(),
            Err(error) => {
                writable = false;
                tracing::error!(path = %path.display(), error = %error, "failed to read stats file; writes disabled");
                HashMap::new()
            }
        };
        Self {
            path,
            users: Mutex::new(users),
            pending: Mutex::new(HashMap::new()),
            writable,
        }
    }

    /// Load from the configured data directory (see `data_dir`).
    pub fn load_default() -> Self {
        let dir = data_dir();
        Self::load(Path::new(&dir).join(STATS_FILE))
    }

    /// Read one user's aggregate, if it exists.
    pub fn get(&self, user: &str) -> Option<UserStats> {
        self.users
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .get(user)
            .cloned()
    }

    /// Remember a started track under its requester key; nothing is written
    /// until it ends.
    pub fn begin(
        &self,
        guild_id: u64,
        user: String,
        artist: String,
        duration_ms: u64,
        now: Instant,
    ) {
        let pending = PendingTrack {
            user,
            artist,
            started: now,
            duration_ms,
            position_ms: None,
        };
        self.pending
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .insert(guild_id, pending);
    }

    /// Remember the node's latest playback position for a guild's track.
    ///
    /// Lavalink stops advancing the position while the player is paused, so
    /// it measures actual listening time better than the wall clock.
    pub fn update_position(&self, guild_id: u64, position_ms: u64) {
        if let Some(pending) = self
            .pending
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .get_mut(&guild_id)
        {
            pending.position_ms = Some(position_ms);
        }
    }

    /// Fold the started track of a guild into its user's stats and persist once.
    ///
    /// `finished` is the node's own verdict (`TrackEndReason::Finished`): it
    /// decides completion instead of inferring it from elapsed time, so a
    /// paused track cannot be credited as completed. Returns the updated
    /// aggregate, or `None` when no track was pending.
    pub fn finish(
        &self,
        guild_id: u64,
        now: Instant,
        finished: bool,
    ) -> std::io::Result<Option<UserStats>> {
        let pending = self
            .pending
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .remove(&guild_id);
        let Some(pending) = pending else {
            return Ok(None);
        };
        if !self.writable {
            return Err(unwritable_error(&self.path));
        }
        let wall_ms = u64::try_from(now.saturating_duration_since(pending.started).as_millis())
            .unwrap_or(u64::MAX);
        // `Some(0)` is a real node report (a track paused at the start),
        // not a missing update; only `None` falls back to the wall clock.
        let listened_ms = pending.position_ms.unwrap_or(wall_ms);
        let listened_ms = if pending.duration_ms > 0 {
            listened_ms.min(pending.duration_ms)
        } else {
            listened_ms
        };
        let outcome = if finished {
            PlayOutcome::Completed
        } else if pending.duration_ms > 0 {
            PlayOutcome::Skipped
        } else {
            PlayOutcome::LiveEnded
        };
        // Serialize under the lock and write outside it: disk I/O must never
        // block the Lavalink event loop.
        let (updated, text) = {
            let mut users = self.users.lock().unwrap_or_else(|error| error.into_inner());
            if !users.contains_key(&pending.user) && users.len() >= MAX_USERS {
                // Make room first so the user just updated is never evicted.
                prune_to(&mut users, MAX_USERS - 1);
            }
            let stats = users.entry(pending.user.clone()).or_default();
            apply_play(stats, &pending.artist, listened_ms, outcome);
            let updated = users.get(&pending.user).cloned();
            (updated, serialize_users(&users).to_string())
        };
        write_document(&self.path, &text)?;
        Ok(updated)
    }
}

/// Parse the JSON document, ignoring malformed entries and enforcing the bounds.
pub fn parse_users(value: &Value) -> HashMap<String, UserStats> {
    let mut users = HashMap::new();
    let Some(map) = value.get("users").and_then(Value::as_object) else {
        return users;
    };
    for (user, entry) in map {
        let mut artists = HashMap::new();
        if let Some(map) = entry.get("artists").and_then(Value::as_object) {
            for (name, count) in map {
                if let Some(count) = count.as_u64() {
                    artists.insert(name.clone(), u32::try_from(count).unwrap_or(u32::MAX));
                }
            }
        }
        trim_artists(&mut artists);
        users.insert(
            user.clone(),
            UserStats {
                tracks_played: entry
                    .get("tracks_played")
                    .and_then(Value::as_u64)
                    .unwrap_or(0),
                seconds_listened: entry
                    .get("seconds_listened")
                    .and_then(Value::as_u64)
                    .unwrap_or(0),
                completed: entry.get("completed").and_then(Value::as_u64).unwrap_or(0),
                skipped: entry.get("skipped").and_then(Value::as_u64).unwrap_or(0),
                streak: entry
                    .get("streak")
                    .and_then(Value::as_u64)
                    .map_or(0, |streak| u32::try_from(streak).unwrap_or(u32::MAX)),
                artists,
            },
        );
    }
    prune_users(&mut users);
    users
}

/// Serialize statistics into the documented JSON shape.
pub fn serialize_users(users: &HashMap<String, UserStats>) -> Value {
    let mut map = serde_json::Map::new();
    for (user, stats) in users {
        map.insert(
            user.clone(),
            json!({
                "tracks_played": stats.tracks_played,
                "seconds_listened": stats.seconds_listened,
                "completed": stats.completed,
                "skipped": stats.skipped,
                "streak": stats.streak,
                "artists": stats.artists,
            }),
        );
    }
    json!({ "version": 1, "users": map })
}

/// Replace the document atomically (temporary file + rename).
fn write_document(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        std::fs::create_dir_all(parent)?;
    }
    let temporary = temporary_path(path);
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(&temporary, path)
}

/// Counter that keeps temporary and backup names unique inside one process.
static NEXT_FILE_SEQUENCE: AtomicU64 = AtomicU64::new(0);

/// Temporary path unique to this process and write, so nothing is shared.
fn temporary_path(path: &Path) -> PathBuf {
    let sequence = NEXT_FILE_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    path.with_extension(format!("json.{}.{sequence}.tmp", std::process::id()))
}

/// Move an unreadable document aside so the next write cannot destroy it.
fn quarantine(path: &Path) -> std::io::Result<PathBuf> {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis());
    let sequence = NEXT_FILE_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let backup = path.with_extension(format!("json.corrupt-{stamp}-{sequence}"));
    std::fs::rename(path, &backup)?;
    Ok(backup)
}

/// Error returned when the backing file must not be overwritten.
fn unwritable_error(path: &Path) -> std::io::Error {
    std::io::Error::other(format!(
        "refusing to overwrite an unreadable stats file: {}",
        path.display()
    ))
}

#[cfg(test)]
mod tests {
    use super::{
        apply_play, parse_users, prune_users, serialize_users, user_key, PlayOutcome, StatsStore,
        UserStats, MAX_ARTISTS, MAX_USERS,
    };
    use serde_json::json;
    use std::collections::HashMap;
    use std::time::{Duration, Instant};

    fn temp_dir(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("discordbot-stats-{name}-{}", std::process::id()))
    }

    #[test]
    fn aggregates_plays_completions_and_skips() {
        let mut stats = UserStats::default();
        apply_play(&mut stats, "Artist A", 90_000, PlayOutcome::Completed);
        apply_play(&mut stats, "Artist A", 30_000, PlayOutcome::Skipped);
        apply_play(&mut stats, "Artist B", 120_000, PlayOutcome::Completed);

        assert_eq!(stats.tracks_played, 3);
        assert_eq!(stats.seconds_listened, 240);
        assert_eq!(stats.completed, 2);
        assert_eq!(stats.skipped, 1);
        // The skip reset the streak, then one completion rebuilt it.
        assert_eq!(stats.streak, 1);
        assert_eq!(stats.artists.get("Artist A"), Some(&2));
        assert_eq!(stats.artists.get("Artist B"), Some(&1));
    }

    #[test]
    fn live_tracks_keep_the_streak() {
        let mut stats = UserStats {
            streak: 3,
            ..UserStats::default()
        };
        apply_play(&mut stats, "Radio", 5_000, PlayOutcome::LiveEnded);
        assert_eq!(stats.streak, 3);
        assert_eq!(stats.skipped, 0);
        assert_eq!(stats.completed, 0);
        assert_eq!(stats.tracks_played, 1);
        assert_eq!(stats.seconds_listened, 5);
    }

    #[test]
    fn keys_prefer_the_user_id_and_fall_back_to_the_name() {
        assert_eq!(user_key(Some("42"), Some("ana")), Some("42".to_owned()));
        assert_eq!(user_key(None, Some("ana")), Some("ana".to_owned()));
        assert_eq!(user_key(Some("  "), Some("ana")), Some("ana".to_owned()));
        assert_eq!(user_key(None, None), None);
    }

    #[test]
    fn users_sharing_a_name_keep_separate_stats() {
        let dir = temp_dir("ids");
        let _ = std::fs::remove_dir_all(&dir);
        let store = StatsStore::load(dir.join("stats.json"));
        let now = Instant::now();
        for id in ["1", "2"] {
            let key = user_key(Some(id), Some("ana")).expect("id wins");
            store.begin(9, key, "Artist".to_owned(), 10_000, now);
            store
                .finish(9, now + Duration::from_secs(5), false)
                .expect("persist");
        }
        assert_eq!(store.get("1").expect("first").tracks_played, 1);
        assert_eq!(store.get("2").expect("second").tracks_played, 1);
        assert!(store.get("ana").is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn keeps_only_the_top_artists() {
        let mut stats = UserStats::default();
        for index in 0..(MAX_ARTISTS + 5) as u32 {
            // Artist N plays N + 1 times, so the first ones drop out.
            for _ in 0..=index {
                apply_play(
                    &mut stats,
                    &format!("Artist {index:02}"),
                    1_000,
                    PlayOutcome::Completed,
                );
            }
        }
        assert_eq!(stats.artists.len(), MAX_ARTISTS);
        assert!(!stats.artists.contains_key("Artist 00"));
        assert!(!stats.artists.contains_key("Artist 04"));
        assert_eq!(stats.artists.get("Artist 05"), Some(&6));
        assert_eq!(
            stats.artists.get(&format!("Artist {:02}", MAX_ARTISTS + 4)),
            Some(&(MAX_ARTISTS as u32 + 5))
        );
    }

    #[test]
    fn prunes_the_least_listened_users() {
        let mut users = HashMap::new();
        for index in 0..=MAX_USERS as u64 {
            users.insert(
                format!("user{index:04}"),
                UserStats {
                    seconds_listened: index,
                    tracks_played: 1,
                    ..UserStats::default()
                },
            );
        }
        prune_users(&mut users);
        assert_eq!(users.len(), MAX_USERS);
        assert!(!users.contains_key("user0000"));
        assert!(users.contains_key(&format!("user{MAX_USERS:04}")));
    }

    #[test]
    fn a_full_document_keeps_the_user_it_just_updated() {
        let dir = temp_dir("full");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join("stats.json");
        let users = (0..MAX_USERS)
            .map(|index| {
                (
                    format!("user{index:04}"),
                    UserStats {
                        seconds_listened: 1_000,
                        tracks_played: 1,
                        ..UserStats::default()
                    },
                )
            })
            .collect::<HashMap<_, _>>();
        std::fs::write(&path, serialize_users(&users).to_string()).expect("seed file");

        let store = StatsStore::load(path);
        let now = Instant::now();
        store.begin(1, "newcomer".to_owned(), "Artist".to_owned(), 10_000, now);
        store
            .finish(1, now + Duration::from_secs(5), true)
            .expect("persist");
        // The newcomer has the least time, but it is the entry just written.
        assert_eq!(store.get("newcomer").expect("kept").tracks_played, 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn round_trips_users() {
        let mut users = HashMap::new();
        users.insert(
            "ana".to_owned(),
            UserStats {
                tracks_played: 3,
                seconds_listened: 240,
                completed: 2,
                skipped: 1,
                streak: 1,
                artists: HashMap::from([("Artist A".to_owned(), 2)]),
            },
        );
        users.insert("bea".to_owned(), UserStats::default());
        assert_eq!(parse_users(&serialize_users(&users)), users);
    }

    #[test]
    fn ignores_malformed_documents() {
        for value in [json!(null), json!({}), json!({ "users": [] })] {
            assert!(parse_users(&value).is_empty(), "{value}");
        }
        let parsed = parse_users(&json!({
            "users": {
                "ana": { "tracks_played": "many", "artists": { "A": "x" } }
            }
        }));
        assert_eq!(parsed.get("ana"), Some(&UserStats::default()));
    }

    #[test]
    fn records_a_started_track_once_and_reloads_it() {
        let dir = temp_dir("record");
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("stats.json");
        let store = StatsStore::load(path.clone());
        let now = Instant::now();
        store.begin(7, "ana".to_owned(), "Artist".to_owned(), 100_000, now);
        // Nothing is visible until the track ends.
        assert!(store.get("ana").is_none());

        // Ten minutes of wall clock, but the node only reached second 30:
        // the pause in between must not count.
        store.update_position(7, 30_000);
        let updated = store
            .finish(7, now + Duration::from_secs(600), true)
            .expect("persist")
            .expect("known");
        assert_eq!(updated.tracks_played, 1);
        assert_eq!(updated.seconds_listened, 30);
        assert_eq!(updated.completed, 1);
        assert_eq!(updated.streak, 1);
        // A second end for the same track is ignored.
        assert!(store
            .finish(7, now + Duration::from_secs(700), true)
            .expect("persist")
            .is_none());

        let reloaded = StatsStore::load(path);
        assert_eq!(reloaded.get("ana"), Some(updated));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_reported_position_of_zero_beats_the_wall_clock() {
        let dir = temp_dir("zero-position");
        let _ = std::fs::remove_dir_all(&dir);
        let store = StatsStore::load(dir.join("stats.json"));
        let now = Instant::now();
        store.begin(1, "ana".to_owned(), "Artist".to_owned(), 60_000, now);
        // Paused at the very start: the node reports position 0 while the
        // wall clock keeps running.
        store.update_position(1, 0);
        let updated = store
            .finish(1, now + Duration::from_secs(30), true)
            .expect("persist")
            .expect("known");
        assert_eq!(updated.seconds_listened, 0);
        assert_eq!(updated.completed, 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn falls_back_to_the_monotonic_clock_without_a_position() {
        let dir = temp_dir("fallback");
        let _ = std::fs::remove_dir_all(&dir);
        let store = StatsStore::load(dir.join("stats.json"));
        let now = Instant::now();
        store.begin(1, "ana".to_owned(), "Artist".to_owned(), 60_000, now);
        let updated = store
            .finish(1, now + Duration::from_secs(10), false)
            .expect("persist")
            .expect("known");
        assert_eq!(updated.seconds_listened, 10);
        assert_eq!(updated.skipped, 1);
        assert_eq!(updated.streak, 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn caps_listened_time_at_the_track_length() {
        let dir = temp_dir("cap");
        let _ = std::fs::remove_dir_all(&dir);
        let store = StatsStore::load(dir.join("stats.json"));
        let now = Instant::now();
        store.begin(1, "ana".to_owned(), "Artist".to_owned(), 60_000, now);
        let updated = store
            .finish(1, now + Duration::from_secs(600), true)
            .expect("persist")
            .expect("known");
        assert_eq!(updated.seconds_listened, 60);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn quarantines_an_unreadable_document() {
        let dir = temp_dir("corrupt");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join("stats.json");
        std::fs::write(&path, "not json").expect("corrupt file");

        let store = StatsStore::load(path.clone());
        assert!(store.get("ana").is_none());

        let backups: Vec<std::path::PathBuf> = std::fs::read_dir(&dir)
            .expect("dir")
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| {
                path.file_name()
                    .is_some_and(|name| name.to_string_lossy().contains(".corrupt-"))
            })
            .collect();
        assert_eq!(backups.len(), 1);
        assert_eq!(
            std::fs::read_to_string(&backups[0]).expect("backup"),
            "not json"
        );
        assert!(
            !path.exists(),
            "the unreadable file must not remain in place"
        );

        let now = Instant::now();
        store.begin(1, "ana".to_owned(), "Artist".to_owned(), 10_000, now);
        store
            .finish(1, now + Duration::from_secs(5), true)
            .expect("fresh file is writable");
        let reloaded = StatsStore::load(path);
        assert_eq!(reloaded.get("ana").expect("reloaded").tracks_played, 1);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
