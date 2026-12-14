use crate::config::ConfigError;

/// Central error type shared by the library and binary.
#[derive(Debug, thiserror::Error)]
pub enum BotError {
    #[error("configuration error: {0}")]
    Config(#[from] ConfigError),
    #[error("environment error: {0}")]
    Environment(#[from] dotenvy::Error),
    #[error("logging initialization failed: {0}")]
    Logging(String),
    #[error("Discord API error")]
    Discord(Box<serenity::Error>),
    #[error("invalid seek position: {0}")]
    InvalidSeek(String),
    #[error("invalid loop mode: {0}")]
    InvalidLoopMode(String),
    #[error("invalid equalizer band: {0}")]
    InvalidBand(u8),
    #[error("invalid volume: {0}")]
    InvalidVolume(String),
    #[error("invalid queue index: {0}")]
    InvalidQueueIndex(String),
    #[error("invalid component id: {0}")]
    InvalidComponent(String),
    #[error("interactive control is no longer valid")]
    StaleControl,
    #[error("no active player in this guild")]
    NoActivePlayer,
    #[error("voice connection failed: {0}")]
    Voice(String),
    #[error("track operation failed: {0}")]
    Track(String),
    #[error("invalid playback query: {0}")]
    InvalidQuery(String),
    #[error("author is not in a voice channel")]
    NotInVoice,
    #[error("author is not the DJ")]
    NotDj,
    #[error("author cannot manage this guild")]
    NotManager,
    #[error("settings error: {0}")]
    Settings(String),
    #[error("invalid locale: {0}")]
    InvalidLocale(String),
    #[error("the queue is empty")]
    QueueEmpty,
    #[error("Lavalink error: {0}")]
    Lavalink(String),
    #[error("lyrics error: {0}")]
    Lyrics(String),
    #[error("{0}")]
    Message(String),
}

impl From<serenity::Error> for BotError {
    fn from(error: serenity::Error) -> Self {
        Self::Discord(Box::new(error))
    }
}

impl BotError {
    /// Return a short, safe message suitable for Discord replies.
    ///
    /// Internal details, paths, and secrets are intentionally excluded. The
    /// text comes from the locale catalog, defaulting to Spanish.
    pub fn user_message(&self) -> &'static str {
        self.user_message_for(crate::i18n::Locale::default())
    }

    /// Localized version of [`Self::user_message`].
    pub fn user_message_for(&self, locale: crate::i18n::Locale) -> &'static str {
        crate::i18n::error_text(locale, self.key())
    }

    fn key(&self) -> crate::i18n::ErrorKey {
        use crate::i18n::ErrorKey;
        match self {
            Self::Config(_) | Self::Environment(_) | Self::Logging(_) => ErrorKey::Misconfigured,
            Self::Discord(_) => ErrorKey::Discord,
            Self::Voice(_) => ErrorKey::Voice,
            Self::Track(_) => ErrorKey::Track,
            Self::InvalidVolume(_) => ErrorKey::InvalidVolume,
            Self::InvalidBand(_) => ErrorKey::InvalidBand,
            Self::InvalidQueueIndex(_) => ErrorKey::InvalidQueueIndex,
            Self::InvalidComponent(_) | Self::StaleControl => ErrorKey::InvalidControl,
            Self::InvalidSeek(_) => ErrorKey::InvalidSeek,
            Self::InvalidLoopMode(_) => ErrorKey::InvalidLoopMode,
            Self::InvalidLocale(_) => ErrorKey::InvalidLocale,
            Self::NoActivePlayer => ErrorKey::NoActivePlayer,
            Self::InvalidQuery(_) => ErrorKey::InvalidQuery,
            Self::NotInVoice => ErrorKey::NotInVoice,
            Self::NotDj => ErrorKey::NotDj,
            Self::NotManager => ErrorKey::NotManager,
            Self::Settings(_) => ErrorKey::Settings,
            Self::QueueEmpty => ErrorKey::QueueEmpty,
            Self::Lavalink(_) => ErrorKey::Lavalink,
            Self::Lyrics(_) => ErrorKey::Lyrics,
            Self::Message(_) => ErrorKey::Generic,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::BotError;
    use crate::config::ConfigError;

    #[test]
    fn config_error_display_and_user_message() {
        let error = BotError::from(ConfigError::MissingDiscordToken);

        assert_eq!(
            error.to_string(),
            "configuration error: DISCORD_TOKEN is not set"
        );
        assert_eq!(
            error.user_message(),
            "El bot está mal configurado. Contacta al administrador del servidor."
        );
    }

    #[test]
    fn displays_internal_detail_for_diagnostics() {
        let error = BotError::InvalidQuery("missing-query".to_owned());
        assert_eq!(error.to_string(), "invalid playback query: missing-query");

        let error = BotError::Voice("permission denied".to_owned());
        assert_eq!(
            error.to_string(),
            "voice connection failed: permission denied"
        );
    }

    #[test]
    fn maps_simple_variants_to_english_user_messages() {
        let cases = [
            (
                BotError::NotInVoice,
                "Debes unirte a un canal de voz antes de usar este comando.",
            ),
            (BotError::QueueEmpty, "La cola está vacía."),
            (
                BotError::InvalidQuery(String::new()),
                "El enlace o la búsqueda no es válida.",
            ),
            (
                BotError::Lavalink("failed".to_owned()),
                "No se pudieron cargar los datos de la pista. Inténtalo de nuevo más tarde.",
            ),
            (
                BotError::Logging("subscriber".to_owned()),
                "El bot está mal configurado. Contacta al administrador del servidor.",
            ),
            (
                BotError::Lyrics("timeout".to_owned()),
                "No se pudo obtener la letra. Inténtalo de nuevo más tarde.",
            ),
        ];

        for (error, expected) in cases {
            assert_eq!(error.user_message(), expected);
        }
    }

    #[test]
    fn user_message_does_not_leak_internal_details() {
        let marker = "internal-only-marker";
        let error = BotError::Lavalink(marker.to_owned());

        assert!(error.to_string().contains(marker));
        assert!(!error.user_message().contains(marker));
    }
}
