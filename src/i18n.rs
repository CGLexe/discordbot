//! Locale catalogs for user-facing text.
//!
//! Commands still hold their own literals; this module is the catalog used by
//! central messages (errors and playlist rejections) and the seam where the
//! remaining strings migrate. Every lookup is exhaustive at compile time, and
//! an unknown or unset guild preference falls back to Spanish.

/// Supported languages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Locale {
    /// Spanish, the project default.
    #[default]
    Es,
    /// English.
    En,
}

impl Locale {
    /// Parse a stored code (`es` or `en`), case-insensitively.
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "es" | "espanol" | "español" | "spanish" => Some(Self::Es),
            "en" | "english" | "ingles" | "inglés" => Some(Self::En),
            _ => None,
        }
    }

    /// Stable code used in settings and documentation.
    pub fn code(self) -> &'static str {
        match self {
            Self::Es => "es",
            Self::En => "en",
        }
    }

    /// Every supported locale, for autocomplete and tests.
    pub const ALL: [Locale; 2] = [Locale::Es, Locale::En];
}

/// Resolve a stored preference, falling back to the default locale.
pub fn locale_from_setting(value: Option<&str>) -> Locale {
    value.and_then(Locale::parse).unwrap_or_default()
}

/// Central `BotError` messages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKey {
    Misconfigured,
    Discord,
    Voice,
    Track,
    InvalidVolume,
    InvalidBand,
    InvalidQueueIndex,
    InvalidControl,
    InvalidSeek,
    InvalidLoopMode,
    InvalidLocale,
    NoActivePlayer,
    InvalidQuery,
    NotInGuild,
    WrongGuild,
    InvalidSelection,
    MissingBotPermissions,
    MissingUserPermissions,
    InvalidArguments,
    Internal,
    NotInVoice,
    NotDj,
    NotManager,
    Settings,
    QueueEmpty,
    Lavalink,
    Lyrics,
    Generic,
}

/// Messages for `BotError` in a locale.
pub fn error_text(locale: Locale, key: ErrorKey) -> &'static str {
    match locale {
        Locale::Es => match key {
            ErrorKey::Misconfigured => {
                "El bot está mal configurado. Contacta al administrador del servidor."
            }
            ErrorKey::Discord => "No se pudo conectar con Discord. Inténtalo de nuevo más tarde.",
            ErrorKey::Voice => "No se pudo unir al canal de voz. Revisa los permisos del bot.",
            ErrorKey::Track => "Falló la reproducción. Inténtalo de nuevo.",
            ErrorKey::InvalidVolume => "El volumen debe estar entre 0 y 150.",
            ErrorKey::InvalidBand => "La banda del ecualizador debe estar entre 1 y 15.",
            ErrorKey::InvalidQueueIndex => "Esa posición de la cola no es válida.",
            ErrorKey::InvalidControl => {
                "Ese control ya no es válido. Usa /nowplaying para obtener controles nuevos."
            }
            ErrorKey::InvalidSeek => {
                "Esa posición no es válida o está fuera de la pista. Usa 90, 01:30, +15 o -30."
            }
            ErrorKey::InvalidLoopMode => "Elige un modo de repetición: off, track o queue.",
            ErrorKey::InvalidLocale => "Idioma no válido. Usa es, en o default.",
            ErrorKey::NoActivePlayer => "No hay un reproductor activo aquí. Usa /play primero.",
            ErrorKey::InvalidQuery => "El enlace o la búsqueda no es válida.",
            ErrorKey::NotInGuild => "Este comando solo se puede usar en un servidor.",
            ErrorKey::WrongGuild => "Ese componente pertenece a otro servidor.",
            ErrorKey::InvalidSelection => "Selección no válida.",
            ErrorKey::MissingBotPermissions => "Al bot le faltan permisos para este comando.",
            ErrorKey::MissingUserPermissions => "Te faltan permisos para este comando.",
            ErrorKey::InvalidArguments => "Sintaxis o entrada del comando no válida.",
            ErrorKey::Internal => "Ocurrió un error interno. Inténtalo de nuevo más tarde.",
            ErrorKey::NotInVoice => "Debes unirte a un canal de voz antes de usar este comando.",
            ErrorKey::NotDj => "Necesitas el rol DJ para usar este comando.",
            ErrorKey::NotManager => "Solo quien administra el servidor puede cambiar los ajustes.",
            ErrorKey::Settings => "No se pudieron guardar los ajustes. Inténtalo de nuevo.",
            ErrorKey::QueueEmpty => "La cola está vacía.",
            ErrorKey::Lavalink => {
                "No se pudieron cargar los datos de la pista. Inténtalo de nuevo más tarde."
            }
            ErrorKey::Lyrics => "No se pudo obtener la letra. Inténtalo de nuevo más tarde.",
            ErrorKey::Generic => "Algo salió mal. Inténtalo de nuevo más tarde.",
        },
        Locale::En => match key {
            ErrorKey::Misconfigured => {
                "The bot is misconfigured. Please contact the server administrator."
            }
            ErrorKey::Discord => "Could not reach Discord. Please try again later.",
            ErrorKey::Voice => {
                "Could not join the voice channel. Please check the bot's permissions."
            }
            ErrorKey::Track => "Playback failed. Please try again.",
            ErrorKey::InvalidVolume => "Volume must be between 0 and 150.",
            ErrorKey::InvalidBand => "The equalizer band must be between 1 and 15.",
            ErrorKey::InvalidQueueIndex => "That queue position is invalid.",
            ErrorKey::InvalidControl => {
                "That control is no longer valid. Use /nowplaying for fresh controls."
            }
            ErrorKey::InvalidSeek => {
                "That position is invalid or outside this track. Use 90, 01:30, +15 or -30."
            }
            ErrorKey::InvalidLoopMode => "Choose a loop mode: off, track or queue.",
            ErrorKey::InvalidLocale => "Invalid language. Use es, en or default.",
            ErrorKey::NoActivePlayer => "No active player here. Use /play first.",
            ErrorKey::InvalidQuery => "The link or search query is invalid.",
            ErrorKey::NotInGuild => "This command can only be used in a server.",
            ErrorKey::WrongGuild => "That component belongs to another server.",
            ErrorKey::InvalidSelection => "Invalid selection.",
            ErrorKey::MissingBotPermissions => "The bot is missing permissions for this command.",
            ErrorKey::MissingUserPermissions => "You are missing permissions for this command.",
            ErrorKey::InvalidArguments => "Invalid command syntax or input.",
            ErrorKey::Internal => "An internal error occurred. Please try again later.",
            ErrorKey::NotInVoice => "You must join a voice channel before using this command.",
            ErrorKey::NotDj => "You need the DJ role to use this command.",
            ErrorKey::NotManager => "Only guild managers can change settings.",
            ErrorKey::Settings => "Could not save the settings. Please try again.",
            ErrorKey::QueueEmpty => "The queue is empty.",
            ErrorKey::Lavalink => "Could not load track data. Please try again later.",
            ErrorKey::Lyrics => "Could not fetch lyrics. Please try again later.",
            ErrorKey::Generic => "Something went wrong. Please try again later.",
        },
    }
}

/// Rejections raised while saving or reading playlists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaylistKey {
    EmptyName,
    NameTooLong,
    TooManyPlaylists,
    EmptyPlaylist,
}

/// Messages for playlist rejections in a locale.
pub fn playlist_text(locale: Locale, key: PlaylistKey) -> &'static str {
    match locale {
        Locale::Es => match key {
            PlaylistKey::EmptyName => "El nombre de la playlist no puede estar vacío.",
            PlaylistKey::NameTooLong => "El nombre es demasiado largo (máximo 32 caracteres).",
            PlaylistKey::TooManyPlaylists => "Alcanzaste el máximo de 10 playlists.",
            PlaylistKey::EmptyPlaylist => "No hay pistas que guardar.",
        },
        Locale::En => match key {
            PlaylistKey::EmptyName => "The playlist name cannot be empty.",
            PlaylistKey::NameTooLong => "The name is too long (32 characters max).",
            PlaylistKey::TooManyPlaylists => "You reached the 10-playlist limit.",
            PlaylistKey::EmptyPlaylist => "There are no tracks to save.",
        },
    }
}

/// Texts shown by the `/stats` command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatsKey {
    Title,
    TracksPlayed,
    TimeListened,
    Completed,
    Skipped,
    TopArtists,
    Streak,
    Empty,
    NoArtists,
}

/// Messages for `/stats` in a locale.
pub fn stats_text(locale: Locale, key: StatsKey) -> &'static str {
    match locale {
        Locale::Es => match key {
            StatsKey::Title => "Estadísticas de escucha",
            StatsKey::TracksPlayed => "Pistas escuchadas",
            StatsKey::TimeListened => "Tiempo escuchado",
            StatsKey::Completed => "Completadas",
            StatsKey::Skipped => "Saltadas",
            StatsKey::TopArtists => "Top artistas",
            StatsKey::Streak => "Racha",
            StatsKey::Empty => {
                "Todavía no hay estadísticas de este usuario. Usa /play para empezar."
            }
            StatsKey::NoArtists => "Sin artistas todavía.",
        },
        Locale::En => match key {
            StatsKey::Title => "Listening stats",
            StatsKey::TracksPlayed => "Tracks played",
            StatsKey::TimeListened => "Time listened",
            StatsKey::Completed => "Completed",
            StatsKey::Skipped => "Skipped",
            StatsKey::TopArtists => "Top artists",
            StatsKey::Streak => "Streak",
            StatsKey::Empty => "No stats for this user yet. Use /play to get started.",
            StatsKey::NoArtists => "No artists yet.",
        },
    }
}

#[cfg(test)]
mod tests {
    use super::{
        error_text, locale_from_setting, playlist_text, stats_text, ErrorKey, Locale, PlaylistKey,
        StatsKey,
    };

    #[test]
    fn parses_codes_and_falls_back() {
        assert_eq!(Locale::parse("ES"), Some(Locale::Es));
        assert_eq!(Locale::parse(" en "), Some(Locale::En));
        assert_eq!(Locale::parse("fr"), None);
        assert_eq!(locale_from_setting(None), Locale::Es);
        assert_eq!(locale_from_setting(Some("en")), Locale::En);
        assert_eq!(locale_from_setting(Some("xx")), Locale::Es);
        assert_eq!(Locale::default().code(), "es");
    }

    #[test]
    fn every_message_exists_in_every_locale() {
        let keys = [
            ErrorKey::Misconfigured,
            ErrorKey::Discord,
            ErrorKey::Voice,
            ErrorKey::Track,
            ErrorKey::InvalidVolume,
            ErrorKey::InvalidBand,
            ErrorKey::InvalidQueueIndex,
            ErrorKey::InvalidControl,
            ErrorKey::InvalidSeek,
            ErrorKey::InvalidLoopMode,
            ErrorKey::InvalidLocale,
            ErrorKey::NoActivePlayer,
            ErrorKey::InvalidQuery,
            ErrorKey::NotInGuild,
            ErrorKey::WrongGuild,
            ErrorKey::InvalidSelection,
            ErrorKey::MissingBotPermissions,
            ErrorKey::MissingUserPermissions,
            ErrorKey::InvalidArguments,
            ErrorKey::Internal,
            ErrorKey::NotInVoice,
            ErrorKey::NotDj,
            ErrorKey::NotManager,
            ErrorKey::Settings,
            ErrorKey::QueueEmpty,
            ErrorKey::Lavalink,
            ErrorKey::Lyrics,
            ErrorKey::Generic,
        ];
        for locale in Locale::ALL {
            for key in keys {
                assert!(
                    !error_text(locale, key).trim().is_empty(),
                    "{locale:?} {key:?}"
                );
            }
            for key in [
                PlaylistKey::EmptyName,
                PlaylistKey::NameTooLong,
                PlaylistKey::TooManyPlaylists,
                PlaylistKey::EmptyPlaylist,
            ] {
                assert!(
                    !playlist_text(locale, key).trim().is_empty(),
                    "{locale:?} {key:?}"
                );
            }
            for key in [
                StatsKey::Title,
                StatsKey::TracksPlayed,
                StatsKey::TimeListened,
                StatsKey::Completed,
                StatsKey::Skipped,
                StatsKey::TopArtists,
                StatsKey::Streak,
                StatsKey::Empty,
                StatsKey::NoArtists,
            ] {
                assert!(
                    !stats_text(locale, key).trim().is_empty(),
                    "{locale:?} {key:?}"
                );
            }
        }
    }
}
