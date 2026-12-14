pub mod autoplay;
pub mod filter;
pub mod help;
pub mod history;
pub mod lyrics;
pub mod mode247;
pub mod ping;
pub mod play;
pub mod playback;
pub mod playlist;
pub mod queue;
pub mod radio;
pub mod search;
pub mod settings;
pub mod stats;
pub mod voice;

pub use ping::ping;

pub fn commands() -> Vec<poise::Command<crate::state::BotData, crate::error::BotError>> {
    vec![
        ping(),
        play::play(),
        play::play_next(),
        search::search(),
        playback::skip(),
        playback::vote_skip(),
        playback::stop(),
        playback::volume(),
        playback::pause(),
        playback::resume(),
        playback::replay(),
        playback::previous(),
        playback::seek(),
        playback::now_playing(),
        playback::loop_mode(),
        playlist::playlist(),
        settings::settings(),
        queue::queue(),
        radio::radio(),
        queue::queueremove(),
        queue::queuejump(),
        queue::queuemove(),
        queue::queueclear(),
        queue::shuffleq(),
        history::history(),
        stats::stats(),
        filter::filter(),
        filter::eq(),
        autoplay::autoplay(),
        mode247::mode_247(),
        lyrics::lyrics(),
        help::help(),
        voice::join(),
        voice::leave(),
    ]
}

/// Locale configured for a guild, or the default when unknown.
pub(crate) fn guild_locale(
    data: &crate::state::BotData,
    guild_id: Option<serenity::model::id::GuildId>,
) -> crate::i18n::Locale {
    let stored = guild_id.and_then(|id| data.settings.get(id.get()).locale);
    crate::i18n::locale_from_setting(stored.as_deref())
}

/// Persist the guild's current playback preferences after a change.
pub(crate) async fn save_guild_playback(
    data: &crate::state::BotData,
    guild_id: serenity::model::id::GuildId,
) {
    let session = data.guild_states.session(guild_id.get());
    let (volume, mode_247, autoplay) = {
        let details = session.details.lock().await;
        (details.volume, details.mode_247, details.autoplay)
    };
    let loop_mode = session.loop_control.mode().as_str();
    if let Err(error) =
        data.settings
            .save_playback(guild_id.get(), volume, loop_mode, mode_247, autoplay)
    {
        tracing::warn!(guild_id = %guild_id, error = %error, "failed to persist playback settings");
    }
}

/// Enforce the guild's DJ role for destructive playback commands.
///
/// The member comes from the interaction payload: without the privileged
/// members intent the cache is not authoritative, so a cache miss denies.
pub(crate) async fn require_dj(
    ctx: poise::Context<'_, crate::state::BotData, crate::error::BotError>,
    guild_id: serenity::model::id::GuildId,
) -> Result<(), crate::error::BotError> {
    let dj_role = ctx.data().settings.get(guild_id.get()).dj_role;
    if dj_role.is_none() {
        return Ok(());
    }
    let member = ctx
        .author_member()
        .await
        .ok_or(crate::error::BotError::NotDj)?;
    let guild = ctx
        .cache()
        .guild(guild_id)
        .ok_or(crate::error::BotError::NotDj)?;
    if crate::dj::is_dj(&guild, &member, dj_role) {
        Ok(())
    } else {
        Err(crate::error::BotError::NotDj)
    }
}

#[cfg(test)]
mod tests {
    use super::commands;

    #[test]
    fn registers_every_command_with_its_public_name() {
        let names = commands()
            .iter()
            .map(|command| command.name.to_string())
            .collect::<Vec<_>>();
        assert_eq!(names.len(), 34);
        assert!(names.contains(&"play".to_owned()));
        assert!(names.contains(&"previous".to_owned()));
        assert!(names.contains(&"playnext".to_owned()));
        assert!(names.contains(&"voteskip".to_owned()));
        assert!(names.contains(&"settings".to_owned()));
        assert!(names.contains(&"playlist".to_owned()));
        assert!(names.contains(&"eq".to_owned()));
        assert!(names.contains(&"search".to_owned()));
        assert!(names.contains(&"radio".to_owned()));
        assert!(names.contains(&"stats".to_owned()));
        assert!(!names.contains(&"play_next".to_owned()));
    }
}
