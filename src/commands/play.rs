use std::time::Instant;

use poise::CreateReply;

use lavalink_rs::model::track::TrackData;

use crate::audio::loader::{load_tracks, track_duration, track_url, LoadedTracks};
use crate::audio::query::classify;
use crate::audio::voice::{channel_is_cached, current_voice_channel, ensure_player_context};
use crate::error::BotError;
use crate::queue::{front_batch, MAX_QUEUE_SIZE};
use crate::state::BotData;
use crate::ui::embeds;

/// Where a newly loaded track enters the queue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum QueueSlot {
    /// After every queued track (regular playback).
    Back,
    /// Right after the current track.
    Front,
}

impl QueueSlot {
    fn single_reply(self, title: &str) -> (&'static str, String) {
        match self {
            Self::Back => (
                "Pista añadida a la cola",
                format!("**{title}** se añadió a la cola"),
            ),
            Self::Front => (
                "Pista añadida a continuación",
                format!("**{title}** sonará a continuación"),
            ),
        }
    }

    fn playlist_reply(self, added: usize, total: usize, name: &str) -> (&'static str, String) {
        let description = if added < total {
            format!("Se añadieron **{added}** de {total} pistas de **{name}**")
        } else {
            format!("Se añadieron {added} pistas de **{name}**")
        };
        match self {
            Self::Back => ("Playlist añadida", description),
            Self::Front => ("Playlist añadida a continuación", description),
        }
    }
}

/// Reproduce una URL o busca en YouTube; la añade a la cola si hay algo sonando.
#[poise::command(slash_command, guild_only)]
pub async fn play(
    ctx: poise::Context<'_, BotData, BotError>,
    #[description = "URL de YouTube o término de búsqueda"]
    #[autocomplete = "crate::autocomplete::play_query"]
    query: String,
) -> Result<(), BotError> {
    run(ctx, query, QueueSlot::Back, "play").await
}

/// Reproduce una URL o búsqueda justo después de la pista actual.
#[poise::command(slash_command, guild_only, rename = "playnext")]
pub async fn play_next(
    ctx: poise::Context<'_, BotData, BotError>,
    #[description = "URL de YouTube o término de búsqueda"]
    #[autocomplete = "crate::autocomplete::play_query"]
    query: String,
) -> Result<(), BotError> {
    run(ctx, query, QueueSlot::Front, "playnext").await
}

/// What happened when a resolved track was handed to the player.
pub(crate) enum EnqueueOutcome {
    /// Nothing was playing; the track started immediately.
    Started,
    /// The track entered the queue.
    Queued,
    /// The queue was full and the track was dropped.
    Full,
}

/// Attach requester metadata and either start or queue a resolved track.
///
/// The display name keeps the existing UI working; the stable id lets
/// statistics survive renames and separate users with the same name.
pub(crate) async fn enqueue_track(
    player_ctx: &lavalink_rs::prelude::PlayerContext,
    track: TrackData,
    requester: &str,
    requester_id: &str,
    slot: QueueSlot,
) -> Result<EnqueueOutcome, BotError> {
    let mut track = track;
    track.user_data = Some(serde_json::json!({
        "requester": requester,
        "requester_id": requester_id,
    }));
    let player = player_ctx
        .get_player()
        .await
        .map_err(|e| BotError::Lavalink(e.to_string()))?;
    if player.track.is_none() {
        player_ctx
            .play_now(&track)
            .await
            .map_err(|e| BotError::Lavalink(e.to_string()))?;
        return Ok(EnqueueOutcome::Started);
    }
    let queue_ref = player_ctx.get_queue();
    let count = queue_ref
        .get_count()
        .await
        .map_err(|e| BotError::Lavalink(e.to_string()))?;
    if count >= MAX_QUEUE_SIZE {
        return Ok(EnqueueOutcome::Full);
    }
    match slot {
        QueueSlot::Back => queue_ref.push_to_back(track),
        QueueSlot::Front => queue_ref.push_to_front(track),
    }
    .map_err(|e| BotError::Lavalink(e.to_string()))?;
    Ok(EnqueueOutcome::Queued)
}

async fn run(
    ctx: poise::Context<'_, BotData, BotError>,
    query: String,
    slot: QueueSlot,
    command: &'static str,
) -> Result<(), BotError> {
    let command_started = Instant::now();
    ctx.defer().await?;

    let guild_id = ctx
        .guild_id()
        .ok_or_else(|| BotError::Voice("this command must be used in a guild".to_owned()))?;
    let channel_id = current_voice_channel(ctx.cache(), guild_id, ctx.author().id)
        .ok_or(BotError::NotInVoice)?;
    if !channel_is_cached(ctx.cache(), guild_id, channel_id) {
        return Err(BotError::Voice("voice channel is not available".to_owned()));
    }

    let query = classify(&query)?;
    let data = ctx.data();
    let requester = ctx.author().name.clone();
    let requester_id = ctx.author().id.get().to_string();

    let lock = data.guild_lock(guild_id).await;
    let _guard = lock.lock().await;

    // A manual play supersedes any pending autoplay resolution.
    if let Some(session) = data.guild_states.existing_session(guild_id.get()) {
        session.autoplay.cancel();
    }

    // Ensure a player context exists (joins voice if needed).
    let player_ctx =
        ensure_player_context(ctx.serenity_context(), data, guild_id, channel_id).await?;

    // Load tracks from Lavalink.
    let resolve_started = Instant::now();
    let loaded = load_tracks(&data.lavalink, guild_id.get(), &query).await?;
    let resolve_ms = resolve_started.elapsed();

    match loaded {
        LoadedTracks::Single(track) | LoadedTracks::SearchResult(track) => {
            let title = track.info.title.clone();
            let url = track_url(&track);
            let duration = track_duration(&track);
            let outcome =
                enqueue_track(&player_ctx, track, &requester, &requester_id, slot).await?;

            match outcome {
                EnqueueOutcome::Started => {
                    let embed = embeds::now_playing(&title, Some(&url), &requester, duration, None);
                    ctx.send(CreateReply::default().embed(embed)).await?;
                }
                EnqueueOutcome::Queued => {
                    let (reply_title, reply_description) = slot.single_reply(&title);
                    ctx.send(
                        CreateReply::default()
                            .embed(embeds::success(reply_title, reply_description)),
                    )
                    .await?;
                }
                EnqueueOutcome::Full => {
                    ctx.send(CreateReply::default().embed(embeds::error(
                        "La cola está llena",
                        format!("La cola está limitada a {MAX_QUEUE_SIZE} pistas."),
                    )))
                    .await?;
                }
            }

            tracing::info!(
                command = command,
                guild_id = %guild_id,
                resolve_ms = resolve_ms.as_millis() as u64,
                total_ms = command_started.elapsed().as_millis() as u64,
                outcome = match outcome {
                    EnqueueOutcome::Started => "playing",
                    EnqueueOutcome::Queued => "queued",
                    EnqueueOutcome::Full => "queue_full",
                },
                "play command completed"
            );
        }
        LoadedTracks::Playlist { meta, tracks } => {
            let total = tracks.len();
            let queue_ref = player_ctx.get_queue();
            let existing = queue_ref
                .get_count()
                .await
                .map_err(|e| BotError::Lavalink(e.to_string()))?;
            let capacity = MAX_QUEUE_SIZE.saturating_sub(existing);

            // Front insertion happens one track at a time, so the batch is
            // reversed to preserve the playlist order.
            let batch = tracks.into_iter().take(capacity).collect::<Vec<_>>();
            let ordered = match slot {
                QueueSlot::Back => batch,
                QueueSlot::Front => front_batch(batch),
            };

            let mut added = 0usize;
            for track in ordered {
                let mut track_with_data = track;
                track_with_data.user_data = Some(serde_json::json!({
                    "requester": requester,
                    "requester_id": requester_id,
                }));
                let pushed = match slot {
                    QueueSlot::Back => queue_ref.push_to_back(track_with_data),
                    QueueSlot::Front => queue_ref.push_to_front(track_with_data),
                };
                if pushed.is_ok() {
                    added += 1;
                }
            }

            // If nothing was playing, start playback from the queue.
            let player = player_ctx
                .get_player()
                .await
                .map_err(|e| BotError::Lavalink(e.to_string()))?;
            if player.track.is_none() {
                let _ = player_ctx.skip();
            }

            let (reply_title, reply_description) = slot.playlist_reply(added, total, &meta.name);
            ctx.send(CreateReply::default().embed(embeds::success(reply_title, reply_description)))
                .await?;

            tracing::info!(
                command = command,
                guild_id = %guild_id,
                playlist_name = %meta.name,
                tracks_total = total,
                tracks_added = added,
                resolve_ms = resolve_ms.as_millis() as u64,
                total_ms = command_started.elapsed().as_millis() as u64,
                outcome = "playlist",
                "play command completed"
            );
        }
        LoadedTracks::Empty => {
            ctx.send(CreateReply::default().embed(embeds::error(
                "No se encontraron resultados",
                "Ninguna pista coincide con tu búsqueda.",
            )))
            .await?;
        }
    }

    Ok(())
}
