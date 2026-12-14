//! Persistent per-user saved playlists.
//!
//! Stored as a small JSON document next to the guild settings. Writes use the
//! same atomic strategy (temporary file + rename) and are synchronous because
//! the document is tiny and only touched on user action.

use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use lavalink_rs::model::track::TrackData;
use serde_json::{json, Value};

use crate::settings::data_dir;

/// File name inside the data directory.
pub const PLAYLISTS_FILE: &str = "playlists.json";
/// Maximum playlists a user may keep.
pub const MAX_PLAYLISTS_PER_USER: usize = 10;
/// Maximum tracks stored in one playlist.
pub const MAX_TRACKS_PER_PLAYLIST: usize = 25;
/// Maximum characters of a playlist name.
pub const MAX_NAME_CHARS: usize = 32;

/// One saved track with enough metadata to resolve it again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedTrack {
    pub title: String,
    pub author: String,
    /// Playable URI, or a search term when the source had no URI.
    pub uri: String,
}

impl SavedTrack {
    /// Capture a track, falling back to an `author - title` search term.
    pub fn from_track(track: &TrackData) -> Self {
        let uri = track
            .info
            .uri
            .clone()
            .unwrap_or_else(|| format!("{} - {}", track.info.author, track.info.title));
        Self {
            title: track.info.title.clone(),
            author: track.info.author.clone(),
            uri,
        }
    }
}

/// A named list of saved tracks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Playlist {
    pub tracks: Vec<SavedTrack>,
}

/// Reasons a playlist operation can be rejected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaylistError {
    EmptyName,
    NameTooLong,
    TooManyPlaylists,
    EmptyPlaylist,
}

impl PlaylistError {
    pub fn user_message(self) -> &'static str {
        self.user_message_for(crate::i18n::Locale::default())
    }

    pub fn user_message_for(self, locale: crate::i18n::Locale) -> &'static str {
        use crate::i18n::PlaylistKey;
        let key = match self {
            Self::EmptyName => PlaylistKey::EmptyName,
            Self::NameTooLong => PlaylistKey::NameTooLong,
            Self::TooManyPlaylists => PlaylistKey::TooManyPlaylists,
            Self::EmptyPlaylist => PlaylistKey::EmptyPlaylist,
        };
        crate::i18n::playlist_text(locale, key)
    }
}

/// Failure while saving a playlist.
#[derive(Debug)]
pub enum SaveError {
    Rejected(PlaylistError),
    Io(std::io::Error),
}

/// Normalize a user-supplied playlist name.
pub fn normalize_name(input: &str) -> Result<String, PlaylistError> {
    let name = input.trim();
    if name.is_empty() {
        return Err(PlaylistError::EmptyName);
    }
    if name.chars().count() > MAX_NAME_CHARS {
        return Err(PlaylistError::NameTooLong);
    }
    Ok(name.to_lowercase())
}

/// In-memory playlist cache backed by a JSON file.
#[derive(Debug)]
pub struct PlaylistsStore {
    path: PathBuf,
    users: Mutex<HashMap<u64, HashMap<String, Playlist>>>,
    /// False when an unreadable document could not be quarantined: writing
    /// would destroy the only copy, so persistence is refused instead.
    writable: bool,
}

impl PlaylistsStore {
    /// Load playlists from `path`, starting empty when the file is missing.
    pub fn load(path: PathBuf) -> Self {
        let mut writable = true;
        let users = match std::fs::read_to_string(&path) {
            Ok(text) => match serde_json::from_str::<Value>(&text) {
                Ok(value) => parse_users(&value),
                Err(error) => {
                    tracing::warn!(path = %path.display(), error = %error, "playlists file is invalid; starting with defaults");
                    match quarantine(&path) {
                        Ok(backup) => tracing::warn!(
                            path = %path.display(),
                            backup = %backup.display(),
                            "unreadable playlists file quarantined"
                        ),
                        Err(error) => {
                            writable = false;
                            tracing::error!(
                                path = %path.display(),
                                error = %error,
                                "could not quarantine the unreadable playlists file; writes disabled"
                            );
                        }
                    }
                    HashMap::new()
                }
            },
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => HashMap::new(),
            Err(error) => {
                writable = false;
                tracing::error!(path = %path.display(), error = %error, "failed to read playlists file; writes disabled");
                HashMap::new()
            }
        };
        Self {
            path,
            users: Mutex::new(users),
            writable,
        }
    }

    /// Load from the configured data directory (see `data_dir`).
    pub fn load_default() -> Self {
        let dir = data_dir();
        Self::load(Path::new(&dir).join(PLAYLISTS_FILE))
    }

    /// Names of a user's playlists, sorted.
    pub fn list(&self, user_id: u64) -> Vec<String> {
        let users = self.users.lock().unwrap_or_else(|error| error.into_inner());
        let mut names = users
            .get(&user_id)
            .map(|playlists| playlists.keys().cloned().collect::<Vec<_>>())
            .unwrap_or_default();
        names.sort();
        names
    }

    /// Read one playlist.
    pub fn get(&self, user_id: u64, name: &str) -> Option<Playlist> {
        self.users
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .get(&user_id)
            .and_then(|playlists| playlists.get(name))
            .cloned()
    }

    /// Save (or replace) a playlist and persist the change.
    pub fn save(
        &self,
        user_id: u64,
        name: &str,
        tracks: Vec<SavedTrack>,
    ) -> Result<usize, SaveError> {
        if tracks.is_empty() {
            return Err(SaveError::Rejected(PlaylistError::EmptyPlaylist));
        }
        if !self.writable {
            return Err(SaveError::Io(unwritable_error(&self.path)));
        }
        let mut users = self.users.lock().unwrap_or_else(|error| error.into_inner());
        let playlists = users.entry(user_id).or_default();
        if !playlists.contains_key(name) && playlists.len() >= MAX_PLAYLISTS_PER_USER {
            return Err(SaveError::Rejected(PlaylistError::TooManyPlaylists));
        }
        let tracks = tracks
            .into_iter()
            .take(MAX_TRACKS_PER_PLAYLIST)
            .collect::<Vec<_>>();
        let count = tracks.len();
        playlists.insert(name.to_owned(), Playlist { tracks });
        persist(&self.path, &users).map_err(SaveError::Io)?;
        Ok(count)
    }

    /// Delete a playlist; returns whether it existed.
    pub fn delete(&self, user_id: u64, name: &str) -> std::io::Result<bool> {
        if !self.writable {
            return Err(unwritable_error(&self.path));
        }
        let mut users = self.users.lock().unwrap_or_else(|error| error.into_inner());
        let removed = users
            .get_mut(&user_id)
            .is_some_and(|playlists| playlists.remove(name).is_some());
        if removed {
            persist(&self.path, &users)?;
        }
        Ok(removed)
    }
}

/// Parse the JSON document, ignoring malformed entries.
pub fn parse_users(value: &Value) -> HashMap<u64, HashMap<String, Playlist>> {
    let mut users = HashMap::new();
    let Some(map) = value.get("users").and_then(Value::as_object) else {
        return users;
    };
    for (key, playlists) in map {
        let Ok(user_id) = key.parse::<u64>() else {
            continue;
        };
        let Some(playlists) = playlists.as_object() else {
            continue;
        };
        let mut parsed = HashMap::new();
        for (name, entry) in playlists {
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
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            if !tracks.is_empty() {
                parsed.insert(name.clone(), Playlist { tracks });
            }
        }
        if !parsed.is_empty() {
            users.insert(user_id, parsed);
        }
    }
    users
}

/// Serialize playlists into the documented JSON shape.
pub fn serialize_users(users: &HashMap<u64, HashMap<String, Playlist>>) -> Value {
    let mut map = serde_json::Map::new();
    for (user_id, playlists) in users {
        let mut entries = serde_json::Map::new();
        for (name, playlist) in playlists {
            let tracks = playlist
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
            entries.insert(name.clone(), json!({ "tracks": tracks }));
        }
        map.insert(user_id.to_string(), Value::Object(entries));
    }
    json!({ "version": 1, "users": map })
}

fn persist(path: &Path, users: &HashMap<u64, HashMap<String, Playlist>>) -> std::io::Result<()> {
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        std::fs::create_dir_all(parent)?;
    }
    let text = serialize_users(users).to_string();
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
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis());
    let sequence = NEXT_FILE_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let backup = path.with_extension(format!("json.corrupt-{stamp}-{sequence}"));
    std::fs::rename(path, &backup)?;
    Ok(backup)
}

/// Error returned when the backing file must not be overwritten.
fn unwritable_error(path: &Path) -> std::io::Error {
    std::io::Error::other(format!(
        "refusing to overwrite an unreadable playlists file: {}",
        path.display()
    ))
}

#[cfg(test)]
mod tests {
    use super::{
        normalize_name, parse_users, serialize_users, Playlist, PlaylistError, PlaylistsStore,
        SaveError, SavedTrack, MAX_PLAYLISTS_PER_USER, MAX_TRACKS_PER_PLAYLIST,
    };
    use serde_json::json;
    use std::collections::HashMap;

    fn track(uri: &str) -> SavedTrack {
        SavedTrack {
            title: "A Track".to_owned(),
            author: "An Artist".to_owned(),
            uri: uri.to_owned(),
        }
    }

    #[test]
    fn normalizes_names() {
        assert_eq!(normalize_name("  Chill Mix ").unwrap(), "chill mix");
        assert_eq!(normalize_name(""), Err(PlaylistError::EmptyName));
        assert_eq!(
            normalize_name(&"x".repeat(33)),
            Err(PlaylistError::NameTooLong)
        );
    }

    #[test]
    fn round_trips_playlists() {
        let mut users = HashMap::new();
        let mut playlists = HashMap::new();
        playlists.insert(
            "chill".to_owned(),
            Playlist {
                tracks: vec![track("https://example.com/a")],
            },
        );
        users.insert(7, playlists);
        assert_eq!(parse_users(&serialize_users(&users)), users);
    }

    #[test]
    fn ignores_malformed_documents() {
        for value in [
            json!(null),
            json!({}),
            json!({ "users": [] }),
            json!({ "users": { "not-a-number": {} } }),
            json!({ "users": { "7": { "empty": { "tracks": [] } } } }),
        ] {
            assert!(parse_users(&value).is_empty(), "{value}");
        }
    }

    #[test]
    fn enforces_limits() {
        let dir = std::env::temp_dir().join(format!(
            "discordbot-playlists-limits-{}",
            std::process::id()
        ));
        let store = PlaylistsStore::load(dir.join("playlists.json"));
        for index in 0..MAX_PLAYLISTS_PER_USER {
            store
                .save(1, &format!("mix {index}"), vec![track("a")])
                .unwrap();
        }
        assert!(matches!(
            store.save(1, "overflow", vec![track("a")]),
            Err(SaveError::Rejected(PlaylistError::TooManyPlaylists))
        ));
        // Replacing an existing playlist at the cap is allowed.
        store
            .save(1, "mix 0", vec![track("b"), track("c")])
            .unwrap();
        assert_eq!(store.get(1, "mix 0").unwrap().tracks.len(), 2);
        // Tracks are truncated to the cap.
        let many = (0..MAX_TRACKS_PER_PLAYLIST + 1)
            .map(|index| track(&format!("u{index}")))
            .collect();
        assert_eq!(
            store.save(1, "mix 0", many).unwrap(),
            MAX_TRACKS_PER_PLAYLIST
        );
        assert_eq!(
            store.get(1, "mix 0").unwrap().tracks.len(),
            MAX_TRACKS_PER_PLAYLIST
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn persists_and_reloads() {
        let dir =
            std::env::temp_dir().join(format!("discordbot-playlists-disk-{}", std::process::id()));
        let path = dir.join("playlists.json");
        let store = PlaylistsStore::load(path.clone());
        store
            .save(1, "mix", vec![track("https://example.com/a")])
            .unwrap();
        let reloaded = PlaylistsStore::load(path.clone());
        assert_eq!(
            reloaded.get(1, "mix").unwrap().tracks,
            vec![track("https://example.com/a")]
        );
        assert!(reloaded.delete(1, "mix").unwrap());
        assert!(!reloaded.delete(1, "mix").unwrap());
        let empty = PlaylistsStore::load(path);
        assert!(empty.list(1).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn isolates_users() {
        let dir =
            std::env::temp_dir().join(format!("discordbot-playlists-users-{}", std::process::id()));
        let store = PlaylistsStore::load(dir.join("playlists.json"));
        store.save(1, "mine", vec![track("a")]).unwrap();
        assert!(store.get(2, "mine").is_none());
        assert!(store.list(2).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn quarantines_an_unreadable_document() {
        let dir = std::env::temp_dir().join(format!(
            "discordbot-playlists-corrupt-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join("playlists.json");
        std::fs::write(&path, "not json").expect("corrupt file");

        let store = PlaylistsStore::load(path.clone());
        assert!(store.list(1).is_empty());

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

        store.save(1, "mix", vec![track("a")]).expect("fresh file");
        let reloaded = PlaylistsStore::load(path);
        assert!(reloaded.get(1, "mix").is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
