use poise::CreateReply;
use serenity::model::id::GuildId;

use crate::audio::loader::{load_tracks, LoadedTracks};
use crate::audio::query::classify;
use crate::audio::voice::{
    channel_is_cached, current_voice_channel, ensure_player_context, send_voice_state_update,
};
use crate::commands::play::{enqueue_track, EnqueueOutcome, QueueSlot};
use crate::error::BotError;
use crate::sessions::{now_secs, MAX_AGE_SECS};
use crate::state::BotData;
use crate::ui::embeds;

/// Requester label stored on restored queue entries.
const RESTORED_REQUESTER: &str = "restore";

fn command_guild(ctx: poise::Context<'_, BotData, BotError>) -> Result<GuildId, BotError> {
    ctx.guild_id()
        .ok_or_else(|| BotError::Voice("this command must be used in a guild".to_owned()))
}

/// Únete a tu canal de voz actual.
#[poise::command(slash_command, guild_only)]
pub async fn join(ctx: poise::Context<'_, BotData, BotError>) -> Result<(), BotError> {
    ctx.defer().await?;

    let guild_id = command_guild(ctx)?;
    let channel_id = current_voice_channel(ctx.cache(), guild_id, ctx.author().id)
        .ok_or(BotError::NotInVoice)?;
    if !channel_is_cached(ctx.cache(), guild_id, channel_id) {
        return Err(BotError::Voice("voice channel is not available".to_owned()));
    }

    let data = ctx.data();
    let player_ctx =
        ensure_player_context(ctx.serenity_context(), data, guild_id, channel_id).await?;
    let restored = restore_session(ctx, guild_id, &player_ctx).await?;

    let (title, description) = match restored {
        Some(summary) if summary.restored > 0 && summary.skipped > 0 => (
            "Te has unido al canal de voz",
            format!(
                "Se restauraron {} pistas de la sesión anterior; {} no se pudieron resolver.",
                summary.restored, summary.skipped
            ),
        ),
        Some(summary) if summary.restored > 0 => (
            "Te has unido al canal de voz",
            format!(
                "Se restauraron {} pistas de la sesión anterior.",
                summary.restored
            ),
        ),
        Some(summary) => (
            "Te has unido al canal de voz",
            format!(
                "No se pudo restaurar la sesión anterior ({} pistas no disponibles).",
                summary.skipped
            ),
        ),
        None => (
            "Te has unido al canal de voz",
            "Listo para reproducir música con /play.".to_owned(),
        ),
    };

    ctx.send(CreateReply::default().embed(embeds::success(title, description)))
        .await?;
    Ok(())
}

/// Summary of a restore attempt.
struct RestoreSummary {
    restored: usize,
    skipped: usize,
}

/// Restore the guild's saved session into an idle player.
///
/// Returns `None` when there was no usable snapshot or the player is busy;
/// otherwise the counts of restored and skipped tracks. Unresolvable tracks
/// are skipped, never fatal.
async fn restore_session(
    ctx: poise::Context<'_, BotData, BotError>,
    guild_id: GuildId,
    player_ctx: &lavalink_rs::prelude::PlayerContext,
) -> Result<Option<RestoreSummary>, BotError> {
    // Never interrupt something that is already playing.
    let player = player_ctx
        .get_player()
        .await
        .map_err(|error| BotError::Lavalink(error.to_string()))?;
    if player.track.is_some() {
        return Ok(None);
    }
    let queued = player_ctx
        .get_queue()
        .get_count()
        .await
        .map_err(|error| BotError::Lavalink(error.to_string()))?;
    if queued > 0 {
        return Ok(None);
    }

    let data = ctx.data();
    let Some(tracks) = data.sessions.take(guild_id.get(), now_secs(), MAX_AGE_SECS) else {
        return Ok(None);
    };

    let mut summary = RestoreSummary {
        restored: 0,
        skipped: 0,
    };
    for saved in tracks {
        let Ok(query) = classify(&saved.uri) else {
            summary.skipped += 1;
            continue;
        };
        let resolved = match load_tracks(&data.lavalink, guild_id.get(), &query).await {
            Ok(LoadedTracks::Single(track)) | Ok(LoadedTracks::SearchResult(track)) => Some(track),
            Ok(LoadedTracks::Playlist { mut tracks, .. }) if !tracks.is_empty() => {
                Some(tracks.remove(0))
            }
            Ok(_) => None,
            Err(error) => {
                tracing::warn!(
                    guild_id = %guild_id,
                    uri = %saved.uri,
                    error = %error,
                    "failed to resolve restored track"
                );
                None
            }
        };
        let Some(track) = resolved else {
            summary.skipped += 1;
            continue;
        };
        match enqueue_track(
            player_ctx,
            track,
            RESTORED_REQUESTER,
            RESTORED_REQUESTER,
            QueueSlot::Back,
        )
        .await
        {
            Ok(EnqueueOutcome::Full) => summary.skipped += 1,
            Ok(_) => summary.restored += 1,
            Err(error) => {
                tracing::warn!(
                    guild_id = %guild_id,
                    error = %error,
                    "failed to enqueue restored track"
                );
                summary.skipped += 1;
            }
        }
    }
    Ok(Some(summary))
}

/// Sal del canal de voz y vacía la cola.
#[poise::command(slash_command, guild_only)]
pub async fn leave(ctx: poise::Context<'_, BotData, BotError>) -> Result<(), BotError> {
    let guild_id = command_guild(ctx)?;
    crate::commands::require_dj(ctx, guild_id).await?;
    let data = ctx.data();

    let lock = data.guild_lock(guild_id).await;
    let _guard = lock.lock().await;

    // `delete_player` closes the local context and deletes the server-side
    // player in one step. Closing the context manually first would double-close
    // its channel and make `delete_player` fail before its HTTP call.
    if let Err(error) = data.lavalink.delete_player(guild_id.get()).await {
        tracing::warn!(guild_id = %guild_id, error = %error, "failed to delete lavalink player");
    }

    // Send voice state update to disconnect from the channel.
    if let Err(error) =
        send_voice_state_update(&ctx.serenity_context().shard, guild_id, None, false, false)
    {
        tracing::warn!(guild_id = %guild_id, error = %error, "failed to send voice disconnect");
    }

    drop(_guard);
    if let Err(error) = data.sessions.clear(guild_id.get()) {
        tracing::warn!(guild_id = %guild_id, error = %error, "failed to clear session snapshot");
    }
    data.remove_guild_state(guild_id).await;

    ctx.send(CreateReply::default().embed(embeds::success(
        "Has salido del canal de voz",
        "Cola vaciada.",
    )))
    .await?;
    Ok(())
}
