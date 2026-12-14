//! Persistent per-guild settings stored as a small JSON file.
//!
//! Writes are synchronous on purpose: the document holds a few hundred bytes
//! and is only touched when a setting changes, so it never blocks playback.
//! The file is replaced atomically (temporary file + rename) so a crash cannot
//! leave a truncated document behind.

use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use serde_json::{json, Value};

/// Directory used when neither data-directory variable is set.
pub const DEFAULT_DATA_DIR: &str = "data";
/// File name inside the data directory.
pub const SETTINGS_FILE: &str = "settings.json";
/// Preferred name of the data-directory environment variable.
pub const DATA_DIR_ENV: &str = "DISCORD_BOT_DATA_DIR";
/// Legacy name, still accepted as a fallback for existing deployments.
const LEGACY_DATA_DIR_ENV: &str = "WAVEMELO_DATA_DIR";
/// Preferred name of the extra-radio-stations environment variable.
pub const RADIO_EXTRA_ENV: &str = "DISCORD_BOT_RADIO_EXTRA";
/// Legacy name, still accepted as a fallback for existing deployments.
const LEGACY_RADIO_EXTRA_ENV: &str = "WAVEMELO_RADIO_EXTRA";

fn resolve_data_dir(new: Option<String>, legacy: Option<String>) -> String {
    new.or(legacy)
        .unwrap_or_else(|| DEFAULT_DATA_DIR.to_owned())
}

fn resolve_radio_extra(new: Option<String>, legacy: Option<String>) -> String {
    new.or(legacy).unwrap_or_default()
}

/// Data directory from `DISCORD_BOT_DATA_DIR`, falling back to the legacy
/// `WAVEMELO_DATA_DIR` and finally to [DEFAULT_DATA_DIR].
pub fn data_dir() -> String {
    resolve_data_dir(
        std::env::var(DATA_DIR_ENV).ok(),
        std::env::var(LEGACY_DATA_DIR_ENV).ok(),
    )
}

/// Extra radio stations configuration from `DISCORD_BOT_RADIO_EXTRA`, falling
/// back to the legacy `WAVEMELO_RADIO_EXTRA`.
pub fn radio_extra() -> String {
    resolve_radio_extra(
        std::env::var(RADIO_EXTRA_ENV).ok(),
        std::env::var(LEGACY_RADIO_EXTRA_ENV).ok(),
    )
}

/// Persisted per-guild settings.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GuildSettings {
    /// Role allowed to run DJ-protected commands; `None` disables the gate.
    pub dj_role: Option<u64>,
    /// Saved playback volume (0..=150).
    pub volume: Option<u16>,
    /// Saved repeat mode (`off`, `track` or `queue`).
    pub loop_mode: Option<String>,
    /// Saved 24/7 mode.
    pub mode_247: Option<bool>,
    /// Saved autoplay mode.
    pub autoplay: Option<bool>,
    /// Saved language code (`es` or `en`); unset uses the default.
    pub locale: Option<String>,
}

/// In-memory settings cache backed by a JSON file.
#[derive(Debug)]
pub struct SettingsStore {
    path: PathBuf,
    guilds: Mutex<HashMap<u64, GuildSettings>>,
    /// False when an unreadable document could not be quarantined: writing
    /// would destroy the only copy, so persistence is refused instead.
    writable: bool,
}

impl SettingsStore {
    /// Load settings from `path`, starting empty when the file is missing.
    ///
    /// An unreadable or invalid document is logged and treated as empty
    /// instead of silently discarded.
    pub fn load(path: PathBuf) -> Self {
        let mut writable = true;
        let guilds = match std::fs::read_to_string(&path) {
            Ok(text) => match serde_json::from_str::<Value>(&text) {
                Ok(value) => parse_guilds(&value),
                Err(error) => {
                    tracing::warn!(path = %path.display(), error = %error, "settings file is invalid; starting with defaults");
                    match quarantine(&path) {
                        Ok(backup) => tracing::warn!(
                            path = %path.display(),
                            backup = %backup.display(),
                            "unreadable settings file quarantined"
                        ),
                        Err(error) => {
                            writable = false;
                            tracing::error!(
                                path = %path.display(),
                                error = %error,
                                "could not quarantine the unreadable settings file; writes disabled"
                            );
                        }
                    }
                    HashMap::new()
                }
            },
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => HashMap::new(),
            Err(error) => {
                writable = false;
                tracing::error!(path = %path.display(), error = %error, "failed to read settings file; writes disabled");
                HashMap::new()
            }
        };
        Self {
            path,
            guilds: Mutex::new(guilds),
            writable,
        }
    }

    /// Load from the configured data directory (see [data_dir]).
    pub fn load_default() -> Self {
        let dir = data_dir();
        Self::load(Path::new(&dir).join(SETTINGS_FILE))
    }

    /// Read a guild's settings, falling back to defaults.
    pub fn get(&self, guild_id: u64) -> GuildSettings {
        self.guilds
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .get(&guild_id)
            .cloned()
            .unwrap_or_default()
    }

    /// Set the DJ role for a guild and persist the change.
    ///
    /// Returns the updated settings only after the file was written.
    pub fn set_dj_role(&self, guild_id: u64, role: Option<u64>) -> std::io::Result<GuildSettings> {
        self.update(guild_id, |settings| settings.dj_role = role)
    }

    /// Save the guild's language preference (`None` restores the default).
    pub fn set_locale(
        &self,
        guild_id: u64,
        locale: Option<&str>,
    ) -> std::io::Result<GuildSettings> {
        self.update(guild_id, |settings| {
            settings.locale = locale.map(str::to_owned)
        })
    }

    /// Save the playback preferences of a guild (volume, loop, 24/7, autoplay).
    pub fn save_playback(
        &self,
        guild_id: u64,
        volume: u16,
        loop_mode: &str,
        mode_247: bool,
        autoplay: bool,
    ) -> std::io::Result<GuildSettings> {
        self.update(guild_id, |settings| {
            settings.volume = Some(volume);
            settings.loop_mode = Some(loop_mode.to_owned());
            settings.mode_247 = Some(mode_247);
            settings.autoplay = Some(autoplay);
        })
    }

    fn update(
        &self,
        guild_id: u64,
        change: impl FnOnce(&mut GuildSettings),
    ) -> std::io::Result<GuildSettings> {
        if !self.writable {
            return Err(unwritable_error(&self.path));
        }
        let mut guilds = self
            .guilds
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let entry = guilds.entry(guild_id).or_default();
        change(entry);
        let updated = entry.clone();
        persist(&self.path, &guilds)?;
        Ok(updated)
    }
}

/// Parse the JSON document, ignoring unknown or malformed entries.
pub fn parse_guilds(value: &Value) -> HashMap<u64, GuildSettings> {
    let mut guilds = HashMap::new();
    let Some(map) = value.get("guilds").and_then(Value::as_object) else {
        return guilds;
    };
    for (key, entry) in map {
        let Ok(guild_id) = key.parse::<u64>() else {
            continue;
        };
        guilds.insert(
            guild_id,
            GuildSettings {
                dj_role: entry.get("dj_role").and_then(Value::as_u64),
                volume: entry
                    .get("volume")
                    .and_then(Value::as_u64)
                    .and_then(|volume| u16::try_from(volume).ok()),
                loop_mode: entry
                    .get("loop_mode")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                mode_247: entry.get("mode_247").and_then(Value::as_bool),
                autoplay: entry.get("autoplay").and_then(Value::as_bool),
                locale: entry
                    .get("locale")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
            },
        );
    }
    guilds
}

/// Serialize settings into the documented JSON shape.
pub fn serialize_guilds(guilds: &HashMap<u64, GuildSettings>) -> Value {
    let mut map = serde_json::Map::new();
    for (guild_id, settings) in guilds {
        map.insert(
            guild_id.to_string(),
            json!({
                "dj_role": settings.dj_role,
                "volume": settings.volume,
                "loop_mode": settings.loop_mode,
                "mode_247": settings.mode_247,
                "autoplay": settings.autoplay,
                "locale": settings.locale,
            }),
        );
    }
    json!({ "version": 1, "guilds": map })
}

fn persist(path: &Path, guilds: &HashMap<u64, GuildSettings>) -> std::io::Result<()> {
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        std::fs::create_dir_all(parent)?;
    }
    let text = serialize_guilds(guilds).to_string();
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
        "refusing to overwrite an unreadable settings file: {}",
        path.display()
    ))
}

#[cfg(test)]
mod tests {
    use super::{parse_guilds, serialize_guilds, GuildSettings, SettingsStore};
    use serde_json::json;
    use std::collections::HashMap;

    #[test]
    fn round_trips_guild_settings() {
        let mut guilds = HashMap::new();
        guilds.insert(
            1,
            GuildSettings {
                dj_role: Some(42),
                ..GuildSettings::default()
            },
        );
        guilds.insert(
            3,
            GuildSettings {
                volume: Some(80),
                loop_mode: Some("queue".to_owned()),
                mode_247: Some(true),
                autoplay: Some(false),
                locale: Some("en".to_owned()),
                ..GuildSettings::default()
            },
        );
        guilds.insert(2, GuildSettings::default());
        assert_eq!(parse_guilds(&serialize_guilds(&guilds)), guilds);
    }

    #[test]
    fn ignores_malformed_documents() {
        for value in [
            json!(null),
            json!({}),
            json!({ "guilds": [] }),
            json!({ "guilds": { "not-a-number": { "dj_role": 1 } } }),
        ] {
            assert!(parse_guilds(&value).is_empty(), "{value}");
        }
        let parsed = parse_guilds(&json!({ "guilds": { "7": { "dj_role": null } } }));
        assert_eq!(parsed.get(&7), Some(&GuildSettings::default()));
    }

    #[test]
    fn env_resolution_prefers_new_names_and_accepts_legacy() {
        use super::{resolve_data_dir, resolve_radio_extra};

        assert_eq!(
            resolve_data_dir(Some("new".to_owned()), Some("legacy".to_owned())),
            "new"
        );
        assert_eq!(resolve_data_dir(None, Some("legacy".to_owned())), "legacy");
        assert_eq!(resolve_data_dir(None, None), "data");
        assert_eq!(
            resolve_radio_extra(Some("new".to_owned()), Some("legacy".to_owned())),
            "new"
        );
        assert_eq!(
            resolve_radio_extra(None, Some("legacy".to_owned())),
            "legacy"
        );
        assert_eq!(resolve_radio_extra(None, None), "");
    }

    #[test]
    fn persists_and_reloads_from_disk() {
        let dir = std::env::temp_dir().join(format!("discordbot-settings-{}", std::process::id()));
        let path = dir.join("settings.json");
        let store = SettingsStore::load(path.clone());
        store.set_dj_role(9, Some(77)).expect("settings persist");
        store
            .save_playback(9, 120, "track", true, true)
            .expect("playback settings persist");
        store.set_locale(9, Some("en")).expect("locale persists");
        let reloaded = SettingsStore::load(path);
        let settings = reloaded.get(9);
        assert_eq!(settings.dj_role, Some(77));
        assert_eq!(settings.volume, Some(120));
        assert_eq!(settings.loop_mode.as_deref(), Some("track"));
        assert_eq!(settings.mode_247, Some(true));
        assert_eq!(settings.autoplay, Some(true));
        assert_eq!(settings.locale.as_deref(), Some("en"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn quarantines_an_unreadable_document() {
        let dir = std::env::temp_dir().join(format!(
            "discordbot-settings-corrupt-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join("settings.json");
        std::fs::write(&path, "not json").expect("corrupt file");

        let store = SettingsStore::load(path.clone());
        assert_eq!(store.get(7), GuildSettings::default());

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

        store
            .set_dj_role(7, Some(5))
            .expect("fresh file is writable");
        let reloaded = SettingsStore::load(path);
        assert_eq!(reloaded.get(7).dj_role, Some(5));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
