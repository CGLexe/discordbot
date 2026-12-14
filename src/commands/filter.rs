//! Slash command for Lavalink audio-filter presets.

use poise::CreateReply;

use crate::audio::equalizer;
use crate::audio::filters;
use crate::error::BotError;
use crate::playback::ops::require_same_voice;
use crate::state::BotData;
use crate::ui::embeds;

/// Aplica un preajuste de filtro de audio al reproductor actual.
#[poise::command(slash_command, guild_only)]
pub async fn filter(
    ctx: poise::Context<'_, BotData, BotError>,
    #[description = "Preajuste de filtro: bassboost, nightcore, vaporwave, 8d, karaoke, clear"]
    #[autocomplete = "crate::autocomplete::filter_preset"]
    preset: String,
) -> Result<(), BotError> {
    let guild_id = ctx
        .guild_id()
        .ok_or_else(|| BotError::Voice("this command must be used in a guild".to_owned()))?;
    require_same_voice(
        ctx.cache(),
        guild_id,
        ctx.author().id,
        ctx.cache().current_user().id,
    )?;

    let (label, applied) =
        filters::resolve(&preset).ok_or_else(|| BotError::InvalidQuery(preset.clone()))?;

    let data = ctx.data();
    let lock = data.guild_lock(guild_id).await;
    let _guard = lock.lock().await;
    let player = data
        .lavalink
        .get_player_context(guild_id.get())
        .ok_or(BotError::NoActivePlayer)?;
    player
        .set_filters(applied)
        .await
        .map_err(|error| BotError::Lavalink(error.to_string()))?;

    let session = data.guild_states.session(guild_id.get());
    let mut details = session.details.lock().await;
    details.active_filter = if label == "clear" {
        None
    } else {
        Some(label.to_owned())
    };
    // Lavalink replaces the whole filter set, so the custom EQ is gone too.
    details.eq_bands = [0.0; equalizer::BANDS];
    drop(details);
    drop(_guard);

    ctx.send(CreateReply::default().embed(embeds::success(
        "Filtro aplicado",
        format!("El filtro de reproducción es ahora **{label}**."),
    )))
    .await?;
    Ok(())
}

/// Ajusta una banda del ecualizador (1 = graves, 15 = agudos).
#[poise::command(slash_command, guild_only)]
pub async fn eq(
    ctx: poise::Context<'_, BotData, BotError>,
    #[description = "Banda del ecualizador, de 1 a 15"] band: u8,
    #[description = "Ganancia de -0.25 a 1.0 (0 = plana)"] gain: f64,
) -> Result<(), BotError> {
    let guild_id = ctx
        .guild_id()
        .ok_or_else(|| BotError::Voice("this command must be used in a guild".to_owned()))?;
    require_same_voice(
        ctx.cache(),
        guild_id,
        ctx.author().id,
        ctx.cache().current_user().id,
    )?;

    let data = ctx.data();
    let lock = data.guild_lock(guild_id).await;
    let _guard = lock.lock().await;
    let player = data
        .lavalink
        .get_player_context(guild_id.get())
        .ok_or(BotError::NoActivePlayer)?;
    let session = data.guild_states.session(guild_id.get());
    let (applied, bands) = {
        let mut details = session.details.lock().await;
        let applied = equalizer::set_band(&mut details.eq_bands, band, gain)
            .ok_or(BotError::InvalidBand(band))?;
        details.active_filter = Some("ecualizador".to_owned());
        (applied, details.eq_bands)
    };
    player
        .set_filters(equalizer::to_filters(&bands))
        .await
        .map_err(|error| BotError::Lavalink(error.to_string()))?;
    drop(_guard);

    ctx.send(CreateReply::default().embed(embeds::success(
        "Ecualizador actualizado",
        format!("Banda **{band}** ajustada a **{applied:.2}**."),
    )))
    .await?;
    Ok(())
}
