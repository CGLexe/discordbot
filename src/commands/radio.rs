//! Slash command that plays a curated live radio station.

use poise::CreateReply;

use crate::audio::loader::{load_tracks, LoadedTracks};
use crate::audio::query::classify;
use crate::audio::radio;
use crate::audio::voice::{channel_is_cached, current_voice_channel, ensure_player_context};
use crate::commands::play::{enqueue_track, EnqueueOutcome, QueueSlot};
use crate::error::BotError;
use crate::state::BotData;
use crate::ui::embeds;

/// Reproduce una emisora de radio en directo.
#[poise::command(slash_command, guild_only)]
pub async fn radio(
    ctx: poise::Context<'_, BotData, BotError>,
    #[description = "Emisora (sin argumento, muestra la lista)"]
    #[autocomplete = "crate::autocomplete::radio_station"]
    station: Option<String>,
) -> Result<(), BotError> {
    let guild_id = ctx
        .guild_id()
        .ok_or_else(|| BotError::Voice("this command must be used in a guild".to_owned()))?;

    let Some(requested) = station else {
        ctx.send(CreateReply::default().embed(embeds::info(
            "Emisoras disponibles",
            format!(
                "{}\n\nUsa /radio <emisora> para reproducir una.",
                radio::summary()
            ),
        )))
        .await?;
        return Ok(());
    };

    let selected =
        radio::resolve(&requested).ok_or_else(|| BotError::InvalidQuery(requested.clone()))?;
    let channel_id = current_voice_channel(ctx.cache(), guild_id, ctx.author().id)
        .ok_or(BotError::NotInVoice)?;
    if !channel_is_cached(ctx.cache(), guild_id, channel_id) {
        return Err(BotError::Voice("voice channel is not available".to_owned()));
    }

    let data = ctx.data();
    let query = classify(selected.url)?;
    let lock = data.guild_lock(guild_id).await;
    let _guard = lock.lock().await;
    let player_ctx =
        ensure_player_context(ctx.serenity_context(), data, guild_id, channel_id).await?;
    let track = match load_tracks(&data.lavalink, guild_id.get(), &query).await? {
        LoadedTracks::Single(track) | LoadedTracks::SearchResult(track) => track,
        LoadedTracks::Playlist { mut tracks, .. } if !tracks.is_empty() => tracks.remove(0),
        _ => {
            return Err(BotError::Lavalink(
                "unexpected radio stream data".to_owned(),
            ))
        }
    };
    let requester = ctx.author().name.clone();
    let requester_id = ctx.author().id.get().to_string();
    let outcome = enqueue_track(
        &player_ctx,
        track,
        &requester,
        &requester_id,
        QueueSlot::Back,
    )
    .await?;
    drop(_guard);

    let description = match outcome {
        EnqueueOutcome::Started => format!("Sonando **{}** en directo.", selected.name),
        EnqueueOutcome::Queued => format!("**{}** añadida a la cola.", selected.name),
        EnqueueOutcome::Full => {
            ctx.send(CreateReply::default().embed(embeds::error(
                "La cola está llena",
                "Espera a que se reproduzcan algunas pistas.",
            )))
            .await?;
            return Ok(());
        }
    };
    ctx.send(CreateReply::default().embed(embeds::success("Radio en directo", description)))
        .await?;
    Ok(())
}
