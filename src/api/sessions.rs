//! Bearer sessions issued by the Discord OAuth login (remote Studio).
//!
//! Tokens are opaque 32-byte hex strings kept in `data/api_sessions.json`.
//! That file is written with the same restrictive permissions as the API
//! token file, so it is a secret at rest: tokens are never logged and only
//! returned once, to the client that logged in.

use std::collections::HashMap;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::settings::data_dir;

/// File inside the data directory that stores active sessions.
pub const SESSIONS_FILE: &str = "api_sessions.json";
/// Default lifetime of a session: twelve hours.
pub const SESSION_TTL_SECS: u64 = 12 * 60 * 60;

/// One authenticated remote user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionInfo {
    pub user_id: u64,
    pub expires_at: u64,
    /// Discord username captured at login, when the provider sent one.
    pub username: Option<String>,
    /// Discord global display name captured at login, when sent.
    pub global_name: Option<String>,
}

impl SessionInfo {
    /// Whether the session is still valid at `now` (unix seconds).
    #[must_use]
    pub fn is_valid_at(&self, now: u64) -> bool {
        self.expires_at > now
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct SessionRecord {
    token: String,
    user_id: String,
    expires_at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    username: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    global_name: Option<String>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct SessionsDocument {
    sessions: Vec<SessionRecord>,
}

/// Active sessions backed by a JSON file.
#[derive(Debug)]
pub struct SessionStore {
    path: PathBuf,
    sessions: Mutex<HashMap<String, SessionInfo>>,
    /// False when an unreadable document could not be quarantined: writing
    /// would destroy the only copy, so persistence is refused instead.
    writable: bool,
}

impl SessionStore {
    /// Load sessions from `path`, starting empty when the file is missing.
    pub fn load(path: PathBuf) -> Self {
        let mut writable = true;
        let sessions = match std::fs::read_to_string(&path) {
            Ok(text) => match serde_json::from_str::<SessionsDocument>(&text) {
                Ok(document) => {
                    let now = now_secs();
                    let mut expired = 0;
                    let sessions: HashMap<String, SessionInfo> = document
                        .sessions
                        .into_iter()
                        .filter_map(|record| {
                            let user_id = record.user_id.parse().ok()?;
                            let info = SessionInfo {
                                user_id,
                                expires_at: record.expires_at,
                                username: record.username,
                                global_name: record.global_name,
                            };
                            if info.is_valid_at(now) {
                                Some((record.token, info))
                            } else {
                                expired += 1;
                                None
                            }
                        })
                        .collect();
                    if expired > 0 {
                        tracing::info!(expired, "dropping expired API sessions");
                        if let Err(error) = persist(&path, &sessions) {
                            tracing::warn!(path = %path.display(), error = %error, "failed to persist pruned API sessions");
                        }
                    }
                    sessions
                }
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
            Err(error) if error.kind() == ErrorKind::NotFound => HashMap::new(),
            Err(error) => {
                writable = false;
                tracing::error!(path = %path.display(), error = %error, "failed to read sessions file; writes disabled");
                HashMap::new()
            }
        };
        Self {
            path,
            sessions: Mutex::new(sessions),
            writable,
        }
    }

    /// Load from the configured data directory (see `data_dir`).
    #[must_use]
    pub fn load_default() -> Self {
        let dir = data_dir();
        Self::load(Path::new(&dir).join(SESSIONS_FILE))
    }

    /// Issue a session for `user_id` valid for `ttl_secs`.
    ///
    /// # Errors
    ///
    /// Fails when the token cannot be generated or the sessions file cannot
    /// be written.
    pub fn create(&self, user_id: u64, ttl_secs: u64) -> std::io::Result<(String, SessionInfo)> {
        self.create_with_identity(user_id, None, None, ttl_secs)
    }

    /// Issue a session for `user_id` carrying the Discord identity captured
    /// at login (`username`/`global_name` when the provider sent them).
    ///
    /// # Errors
    ///
    /// Fails when the token cannot be generated or the sessions file cannot
    /// be written.
    pub fn create_with_identity(
        &self,
        user_id: u64,
        username: Option<String>,
        global_name: Option<String>,
        ttl_secs: u64,
    ) -> std::io::Result<(String, SessionInfo)> {
        if !self.writable {
            return Err(unwritable_error(&self.path));
        }
        let token = super::generate_token()?;
        let info = SessionInfo {
            user_id,
            expires_at: now_secs().saturating_add(ttl_secs),
            username,
            global_name,
        };
        let mut sessions = self
            .sessions
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        sessions.insert(token.clone(), info.clone());
        persist(&self.path, &sessions)?;
        Ok((token, info))
    }

    /// Resolve a token, dropping it from memory once expired.
    #[must_use]
    pub fn validate(&self, token: &str) -> Option<SessionInfo> {
        let mut sessions = self
            .sessions
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let info = sessions.get(token)?.clone();
        if !info.is_valid_at(now_secs()) {
            sessions.remove(token);
            return None;
        }
        Some(info)
    }

    /// Revoke one token; returns whether it existed.
    ///
    /// # Errors
    ///
    /// Fails when the remaining sessions cannot be written to disk.
    pub fn revoke(&self, token: &str) -> std::io::Result<bool> {
        if !self.writable {
            return Err(unwritable_error(&self.path));
        }
        let mut sessions = self
            .sessions
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let removed = sessions.remove(token).is_some();
        if removed {
            persist(&self.path, &sessions)?;
        }
        Ok(removed)
    }

    /// Revoke every session of one user and return how many were removed.
    ///
    /// # Errors
    ///
    /// Fails when the remaining sessions cannot be written to disk.
    pub fn revoke_user(&self, user_id: u64) -> std::io::Result<usize> {
        if !self.writable {
            return Err(unwritable_error(&self.path));
        }
        let mut sessions = self
            .sessions
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let before = sessions.len();
        sessions.retain(|_, info| info.user_id != user_id);
        let removed = before - sessions.len();
        if removed > 0 {
            persist(&self.path, &sessions)?;
        }
        Ok(removed)
    }
}

/// Write the sessions document atomically with owner-only permissions.
///
/// The temporary file is unique to this process and write, is flushed before
/// the rename and, on Unix, is created with mode 0600. On Windows the ACL is
/// restricted on the temporary file before the rename: a rename replaces the
/// destination, so restricting the final file once would be lost on the next
/// save.
fn persist(path: &Path, sessions: &HashMap<String, SessionInfo>) -> std::io::Result<()> {
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        std::fs::create_dir_all(parent)?;
    }
    let mut records: Vec<SessionRecord> = sessions
        .iter()
        .map(|(token, info)| SessionRecord {
            token: token.clone(),
            user_id: info.user_id.to_string(),
            expires_at: info.expires_at,
            username: info.username.clone(),
            global_name: info.global_name.clone(),
        })
        .collect();
    records.sort_by_key(|record| record.expires_at);
    let text = serde_json::to_string_pretty(&SessionsDocument { sessions: records })
        .map_err(std::io::Error::other)?;

    let temporary = temporary_path(path);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&temporary)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    drop(file);
    #[cfg(windows)]
    super::restrict_permissions(&temporary);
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

/// Seconds since the unix epoch.
fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

#[cfg(test)]
mod tests {
    use super::SessionStore;

    fn temp_store(label: &str) -> (std::path::PathBuf, SessionStore) {
        let dir = std::env::temp_dir().join(format!(
            "discordbot-sessions-{label}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let store = SessionStore::load(dir.join("api_sessions.json"));
        (dir, store)
    }

    #[test]
    fn issues_and_validates_sessions() {
        let (dir, store) = temp_store("roundtrip");
        let (token, info) = store.create(7, 60).expect("session");
        assert_eq!(info.user_id, 7);
        assert_eq!(store.validate(&token), Some(info));
        assert_eq!(store.validate("not-a-token"), None);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn sessions_survive_a_reload() {
        let (dir, store) = temp_store("reload");
        let (token, info) = store.create(9, 60).expect("session");
        drop(store);
        let reloaded = SessionStore::load(dir.join("api_sessions.json"));
        assert_eq!(reloaded.validate(&token), Some(info));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn expired_sessions_are_rejected() {
        let (dir, store) = temp_store("expired");
        let (token, _) = store.create(9, 0).expect("session");
        assert_eq!(store.validate(&token), None);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn revokes_one_token_or_a_whole_user() {
        let (dir, store) = temp_store("revoke");
        let (first, _) = store.create(1, 60).expect("session");
        let (second, _) = store.create(1, 60).expect("session");
        let (other, _) = store.create(2, 60).expect("session");
        assert!(store.revoke(&first).expect("revoke"));
        assert_eq!(store.validate(&first), None);
        assert_eq!(store.revoke_user(1).expect("revoke user"), 1);
        assert_eq!(store.validate(&second), None);
        assert!(store.validate(&other).is_some());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn quarantines_an_unreadable_document() {
        let dir = std::env::temp_dir().join(format!(
            "discordbot-api-sessions-corrupt-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join("api_sessions.json");
        std::fs::write(&path, "not json").expect("corrupt file");

        let store = SessionStore::load(path.clone());
        assert_eq!(store.validate("anything"), None);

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
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn identity_survives_a_reload() {
        let (dir, store) = temp_store("identity-reload");
        let (token, info) = store
            .create_with_identity(
                9,
                Some("user9".to_owned()),
                Some("User Nine".to_owned()),
                60,
            )
            .expect("session");
        drop(store);
        let reloaded = SessionStore::load(dir.join("api_sessions.json"));
        assert_eq!(reloaded.validate(&token), Some(info));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn legacy_records_without_identity_still_load() {
        let dir =
            std::env::temp_dir().join(format!("discordbot-sessions-legacy-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join("api_sessions.json");
        std::fs::write(
            &path,
            r#"{"sessions":[{"token":"legacy-token","user_id":"9","expires_at":4102444800}]}"#,
        )
        .expect("legacy sessions file");
        let store = SessionStore::load(path);
        let info = store.validate("legacy-token").expect("legacy session");
        assert_eq!(info.user_id, 9);
        assert_eq!(info.username, None);
        assert_eq!(info.global_name, None);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn expired_sessions_do_not_reappear_after_a_reload() {
        let (dir, store) = temp_store("pruned");
        let (token, _) = store.create(9, 0).expect("session");
        drop(store);
        let path = dir.join("api_sessions.json");
        let reloaded = SessionStore::load(path.clone());
        assert_eq!(reloaded.validate(&token), None);
        drop(reloaded);
        let text = std::fs::read_to_string(path).expect("sessions file");
        assert!(!text.contains(&token), "expired token was persisted again");
        let _ = std::fs::remove_dir_all(dir);
    }
}
