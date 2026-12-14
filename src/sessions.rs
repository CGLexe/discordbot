//! Persistent per-guild playback snapshots used to restore a session after a restart.
//!
//! The document lives next to the guild settings and playlists and follows the
//! same rules: a small JSON file, a mutex-protected in-memory cache, and atomic
//! writes (temporary file + rename) so a crash cannot leave a truncated
//! document behind. Snapshots are bounded in tracks, guilds and age.

use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};

use crate::playlists::SavedTrack;
use crate::settings::data_dir;

/// File name inside the data directory.
pub const SESSIONS_FILE: &str = "sessions.json";
/// Maximum tracks remembered for one guild.
pub const MAX_TRACKS_PER_GUILD: usize = 100;
/// Maximum guilds kept in the document; the oldest snapshots are dropped.
pub const MAX_GUILDS: usize = 200;
/// Snapshots older than this are discarded instead of restored.
pub const MAX_AGE_SECS: u64 = 24 * 60 * 60;

/// One guild's saved playback snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuildSnapshot {
    /// Unix time, in seconds, when the snapshot was written.
    pub saved_at: u64,
    /// Current track followed by the remaining queue.
    pub tracks: Vec<SavedTrack>,
}

/// Current Unix time in seconds, or 0 before the epoch.
pub fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or_default()
}

/// In-memory snapshot cache backed by a JSON file.
#[derive(Debug)]
pub struct SessionsStore {
    path: PathBuf,
    guilds: Mutex<HashMap<u64, GuildSnapshot>>,
    /// False when an unreadable document could not be quarantined: writing
    /// would destroy the only copy, so persistence is refused instead.
    writable: bool,
}

impl SessionsStore {
    /// Load snapshots from `path`, starting empty when the file is missing or invalid.
    pub fn load(path: PathBuf) -> Self {
        let mut writable = true;
        let guilds = match std::fs::read_to_string(&path) {
            Ok(text) => match serde_json::from_str::<Value>(&text) {
                Ok(value) => parse_sessions(&value),
                Err(error) => {
                    tracing::warn!(path = %path.display(), error = %error, "sessions file is invalid; starting empty");
                    match quarantine(&path) {
                        Ok(backup) => tracing::warn!(
                            path = %path.display(),
                            backup = %backup.display(),
                            "unreadable sessions file quarantined"
                        ),
                        Err(error) => {
                            writable = false;
                            tracing::error!(
                                path = %path.display(),
                                error = %error,
                                "could not quarantine the unreadable sessions file; writes disabled"
                            );
                        }
                    }
                    HashMap::new()
                }
            },
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => HashMap::new(),
            Err(error) => {
                writable = false;
                tracing::error!(path = %path.display(), error = %error, "failed to read sessions file; writes disabled");
                HashMap::new()
            }
        };
        Self {
            path,
            guilds: Mutex::new(guilds),
            writable,
        }
    }

    /// Load from the configured data directory (see `data_dir`).
    pub fn load_default() -> Self {
        let dir = data_dir();
        Self::load(Path::new(&dir).join(SESSIONS_FILE))
    }

    /// Replace a guild's snapshot and persist the change.
    ///
    /// Empty track lists are ignored. Tracks are truncated to
    /// [`MAX_TRACKS_PER_GUILD`] and, when the document is full, the oldest
    /// guild snapshot is evicted so the new one always fits.
    pub fn save(
        &self,
        guild_id: u64,
        tracks: Vec<SavedTrack>,
        now_secs: u64,
    ) -> std::io::Result<()> {
        if tracks.is_empty() {
            return Ok(());
        }
        if !self.writable {
            return Err(unwritable_error(&self.path));
        }
        let mut guilds = self
            .guilds
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if !guilds.contains_key(&guild_id) && guilds.len() >= MAX_GUILDS {
            if let Some((&oldest, _)) = guilds.iter().min_by_key(|(_, snapshot)| snapshot.saved_at)
            {
                guilds.remove(&oldest);
            }
        }
        let tracks = tracks
            .into_iter()
            .take(MAX_TRACKS_PER_GUILD)
            .collect::<Vec<_>>();
        guilds.insert(
            guild_id,
            GuildSnapshot {
                saved_at: now_secs,
                tracks,
            },
        );
        persist(&self.path, &guilds)
    }

    /// Return and delete a guild's snapshot when it is not older than `max_age_secs`.
    ///
    /// Expired snapshots are deleted too, and `None` is returned.
    pub fn take(&self, guild_id: u64, now_secs: u64, max_age_secs: u64) -> Option<Vec<SavedTrack>> {
        // Consuming the snapshot without being able to persist the removal
        // would restore it after a restart, so leave it untouched instead.
        if !self.writable {
            return None;
        }
        let mut guilds = self
            .guilds
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let snapshot = guilds.remove(&guild_id)?;
        if let Err(error) = persist(&self.path, &guilds) {
            tracing::warn!(path = %self.path.display(), error = %error, "failed to persist consumed session snapshot");
        }
        if now_secs.saturating_sub(snapshot.saved_at) > max_age_secs {
            return None;
        }
        if snapshot.tracks.is_empty() {
            return None;
        }
        Some(snapshot.tracks)
    }

    /// Delete a guild's snapshot; returns whether one existed.
    pub fn clear(&self, guild_id: u64) -> std::io::Result<bool> {
        if !self.writable {
            return Err(unwritable_error(&self.path));
        }
        let mut guilds = self
            .guilds
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let removed = guilds.remove(&guild_id).is_some();
        if removed {
            persist(&self.path, &guilds)?;
        }
        Ok(removed)
    }
}

/// Parse the JSON document, ignoring malformed entries and enforcing the bounds.
pub fn parse_sessions(value: &Value) -> HashMap<u64, GuildSnapshot> {
    let mut guilds = HashMap::new();
    let Some(map) = value.get("guilds").and_then(Value::as_object) else {
        return guilds;
    };
    for (key, entry) in map {
        let Ok(guild_id) = key.parse::<u64>() else {
            continue;
        };
        let Some(saved_at) = entry.get("saved_at").and_then(Value::as_u64) else {
            continue;
        };
        let tracks = entry
            .get("tracks")
            .and_then(Value::as_array)
            .map(|tracks| {
                tracks
                    .iter()
                    .filter_map(|track| {
                        Some(SavedTrack {
                            title: track.get("title")?.as_str()?.to_owned(),
                            author: track.get("author")?.as_str()?.to_owned(),
                            uri: track.get("uri")?.as_str()?.to_owned(),
                        })
                    })
                    .take(MAX_TRACKS_PER_GUILD)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        if !tracks.is_empty() {
            guilds.insert(guild_id, GuildSnapshot { saved_at, tracks });
        }
    }
    if guilds.len() > MAX_GUILDS {
        let mut oldest = guilds.keys().copied().collect::<Vec<_>>();
        oldest.sort_by_key(|id| guilds[id].saved_at);
        for id in oldest.into_iter().take(guilds.len() - MAX_GUILDS) {
            guilds.remove(&id);
        }
    }
    guilds
}

/// Serialize snapshots into the documented JSON shape.
pub fn serialize_sessions(guilds: &HashMap<u64, GuildSnapshot>) -> Value {
    let mut map = serde_json::Map::new();
    for (guild_id, snapshot) in guilds {
        let tracks = snapshot
            .tracks
            .iter()
            .map(|track| {
                json!({
                    "title": track.title,
                    "author": track.author,
                    "uri": track.uri,
                })
            })
            .collect::<Vec<_>>();
        map.insert(
            guild_id.to_string(),
            json!({ "saved_at": snapshot.saved_at, "tracks": tracks }),
        );
    }
    json!({ "version": 1, "guilds": map })
}

fn persist(path: &Path, guilds: &HashMap<u64, GuildSnapshot>) -> std::io::Result<()> {
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        std::fs::create_dir_all(parent)?;
    }
    let text = serialize_sessions(guilds).to_string();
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
        "refusing to overwrite an unreadable sessions file: {}",
        path.display()
    ))
}

#[cfg(test)]
mod tests {
    use super::{
        parse_sessions, serialize_sessions, GuildSnapshot, SessionsStore, MAX_AGE_SECS, MAX_GUILDS,
        MAX_TRACKS_PER_GUILD,
    };
    use crate::playlists::SavedTrack;
    use serde_json::json;
    use std::collections::HashMap;

    fn track(uri: &str) -> SavedTrack {
        SavedTrack {
            title: "A Track".to_owned(),
            author: "An Artist".to_owned(),
            uri: uri.to_owned(),
        }
    }

    fn temp_dir(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("discordbot-sessions-{name}-{}", std::process::id()))
    }

    #[test]
    fn round_trips_snapshots() {
        let mut guilds = HashMap::new();
        guilds.insert(
            7,
            GuildSnapshot {
                saved_at: 1_000,
                tracks: vec![track("https://example.com/a"), track("b")],
            },
        );
        guilds.insert(
            9,
            GuildSnapshot {
                saved_at: 2_000,
                tracks: vec![track("c")],
            },
        );
        assert_eq!(parse_sessions(&serialize_sessions(&guilds)), guilds);
    }

    #[test]
    fn ignores_malformed_documents() {
        for value in [
            json!(null),
            json!({}),
            json!({ "guilds": [] }),
            json!({ "guilds": { "not-a-number": { "saved_at": 1, "tracks": [] } } }),
            json!({ "guilds": { "7": { "tracks": [{ "title": "t", "author": "a", "uri": "u" }] } } }),
            json!({ "guilds": { "7": { "saved_at": 1, "tracks": [] } } }),
            json!({ "guilds": { "7": { "saved_at": 1, "tracks": [{ "title": "t" }] } } }),
        ] {
            assert!(parse_sessions(&value).is_empty(), "{value}");
        }
    }

    #[test]
    fn invalid_file_starts_empty() {
        let dir = temp_dir("invalid");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("sessions.json");
        std::fs::write(&path, "not json").unwrap();
        let store = SessionsStore::load(path);
        assert!(store.take(1, 10, MAX_AGE_SECS).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn enforces_track_and_guild_limits() {
        let dir = temp_dir("limits");
        let store = SessionsStore::load(dir.join("sessions.json"));

        let many = (0..MAX_TRACKS_PER_GUILD + 5)
            .map(|index| track(&format!("u{index}")))
            .collect();
        store.save(1, many, 10).unwrap();
        assert_eq!(
            store.take(1, 10, MAX_AGE_SECS).unwrap().len(),
            MAX_TRACKS_PER_GUILD
        );

        for index in 0..MAX_GUILDS as u64 {
            store
                .save(100 + index, vec![track("a")], index + 1)
                .unwrap();
        }
        store
            .save(9999, vec![track("new")], MAX_GUILDS as u64 + 10)
            .unwrap();
        // The oldest guild was evicted; the newest snapshot survived.
        assert!(store
            .take(100, MAX_GUILDS as u64 + 10, MAX_AGE_SECS)
            .is_none());
        assert_eq!(
            store.take(9999, MAX_GUILDS as u64 + 10, MAX_AGE_SECS),
            Some(vec![track("new")])
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn take_expires_and_deletes() {
        let dir = temp_dir("expiry");
        let store = SessionsStore::load(dir.join("sessions.json"));
        store.save(7, vec![track("a")], 1_000).unwrap();
        assert!(store
            .take(7, 1_000 + MAX_AGE_SECS + 1, MAX_AGE_SECS)
            .is_none());
        // Expired snapshots are deleted, not kept for a later attempt.
        assert!(store.take(7, 1_000, MAX_AGE_SECS).is_none());

        store.save(8, vec![track("b")], 1_000).unwrap();
        assert_eq!(store.take(8, 1_500, MAX_AGE_SECS), Some(vec![track("b")]));
        // A consumed snapshot is gone.
        assert!(store.take(8, 1_500, MAX_AGE_SECS).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn clear_removes_only_existing_snapshots() {
        let dir = temp_dir("clear");
        let store = SessionsStore::load(dir.join("sessions.json"));
        store.save(5, vec![track("a")], 1).unwrap();
        assert!(store.clear(5).unwrap());
        assert!(store.take(5, 1, MAX_AGE_SECS).is_none());
        assert!(!store.clear(5).unwrap());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn persists_and_reloads() {
        let dir = temp_dir("disk");
        let path = dir.join("sessions.json");
        let store = SessionsStore::load(path.clone());
        let saved = vec![track("https://example.com/a")];
        store.save(1, saved.clone(), 42).unwrap();
        let reloaded = SessionsStore::load(path);
        assert_eq!(reloaded.take(1, 42, MAX_AGE_SECS), Some(saved));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn quarantines_an_unreadable_document() {
        let dir = temp_dir("corrupt-snapshot");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join("sessions.json");
        std::fs::write(&path, "not json").expect("corrupt file");

        let store = SessionsStore::load(path.clone());
        assert!(store.take(1, 10, MAX_AGE_SECS).is_none());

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

        store.save(1, vec![track("a")], 10).expect("fresh file");
        let reloaded = SessionsStore::load(path);
        assert_eq!(reloaded.take(1, 10, MAX_AGE_SECS), Some(vec![track("a")]));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
