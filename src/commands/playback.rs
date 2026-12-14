use std::time::Instant;

use poise::CreateReply;
use serenity::model::id::GuildId;

use crate::audio::loader::{load_tracks, LoadedTracks};
use crate::audio::looping::{build_queue_cycle, loop_copy, strip_loop_markers, TRACK_LOOP_BUFFER};
use crate::error::BotError;
use crate::playback::ops::{require_same_voice, set_paused, set_volume};
use crate::playback::previous::{forget_previous, previous_identifier, previous_query};
use crate::state::{BotData, LoopMode};
use crate::ui::embeds;
use crate::ui::now_playing;

fn command_guild(ctx: poise::Context<'_, BotData, BotError>) -> Result<GuildId, BotError> {
    ctx.guild_id()
        .ok_or_else(|| BotError::Voice("this command must be used in a guild".to_owned()))
}

/// Salta la pista actual y reproduce la siguiente en la cola.
#[poise::command(slash_command, guild_only)]
pub async fn skip(ctx: poise::Context<'_, BotData, BotError>) -> Result<(), BotError> {
    let command_started = Instant::now();
    let guild_id = command_guild(ctx)?;
    crate::commands::require_dj(ctx, guild_id).await?;
    let data = ctx.data();

    let lock = data.guild_lock(guild_id).await;
    let _guard = lock.lock().await;

    let player_ctx = data
        .lavalink
        .get_player_context(guild_id.get())
        .ok_or(BotError::QueueEmpty)?;

    // Skip advances to the next track in the built-in queue.
    player_ctx
        .skip()
        .map_err(|e| BotError::Track(e.to_string()))?;
    {
        let session = data.guild_states.session(guild_id.get());
        session.autoplay.cancel();
        session.details.lock().await.bump_control_generation();
    }
    drop(_guard);

    let reply_started = Instant::now();
    ctx.send(CreateReply::default().embed(embeds::success(
        "Pista saltada",
        "Reproduciendo la siguiente pista de la cola.",
    )))
    .await?;
    let reply_ms = reply_started.elapsed();

    tracing::info!(
        command = "skip",
        guild_id = %guild_id,
        reply_ms = reply_ms.as_millis() as u64,
        total_ms = command_started.elapsed().as_millis() as u64,
        outcome = "skipped",
        "skip command completed"
    );
    Ok(())
}

/// Vota para saltar la pista actual; salta cuando la mayoría del canal acepta.
#[poise::command(slash_command, guild_only, rename = "voteskip")]
pub async fn vote_skip(ctx: poise::Context<'_, BotData, BotError>) -> Result<(), BotError> {
    let guild_id = command_guild(ctx)?;
    let channel_id = require_same_voice(
        ctx.cache(),
        guild_id,
        ctx.author().id,
        ctx.cache().current_user().id,
    )?;

    let data = ctx.data();
    let lock = data.guild_lock(guild_id).await;
    let _guard = lock.lock().await;

    let player_ctx = crate::playback::ops::require_player(data, guild_id)?;
    let listeners = crate::audio::idle::listeners_in_channel(
        ctx.cache(),
        guild_id,
        channel_id,
        ctx.cache().current_user().id,
    )
    .unwrap_or(1);
    let required = crate::state::required_skip_votes(listeners);
    let session = data.guild_states.session(guild_id.get());
    let votes = session
        .details
        .lock()
        .await
        .register_skip_vote(ctx.author().id);

    if votes >= required {
        player_ctx
            .skip()
            .map_err(|error| BotError::Track(error.to_string()))?;
        session.autoplay.cancel();
        session.details.lock().await.bump_control_generation();
        drop(_guard);
        ctx.send(CreateReply::default().embed(embeds::success(
            "Pista saltada",
            format!("La mayoría votó para saltar ({votes}/{required})."),
        )))
        .await?;
    } else {
        drop(_guard);
        ctx.send(CreateReply::default().ephemeral(true).embed(embeds::info(
            "Voto registrado",
            format!("{votes}/{required} votos para saltar la pista actual."),
        )))
        .await?;
    }
    Ok(())
}

/// Detiene la reproducción y vacía la cola, permaneciendo en el canal de voz.
#[poise::command(slash_command, guild_only)]
pub async fn stop(ctx: poise::Context<'_, BotData, BotError>) -> Result<(), BotError> {
    let command_started = Instant::now();
    let guild_id = command_guild(ctx)?;
    crate::commands::require_dj(ctx, guild_id).await?;
    let data = ctx.data();

    let lock = data.guild_lock(guild_id).await;
    let _guard = lock.lock().await;

    if let Some(player_ctx) = data.lavalink.get_player_context(guild_id.get()) {
        // Clear the queue first to prevent auto-advance, then stop the track.
        let queue_ref = player_ctx.get_queue();
        let _ = queue_ref.clear();
        if let Err(error) = player_ctx.stop_now().await {
            tracing::warn!(guild_id = %guild_id, error = %error, "failed to stop playback");
        }
        let session = data.guild_states.session(guild_id.get());
        // A manual stop must abort any pending autoplay resolution.
        session.autoplay.cancel();
        session.details.lock().await.bump_control_generation();
    }
    drop(_guard);

    ctx.send(CreateReply::default().embed(embeds::success(
        "Reproducción detenida",
        "Cola vaciada. Usa /leave para desconectarte del canal de voz.",
    )))
    .await?;

    tracing::info!(
        command = "stop",
        guild_id = %guild_id,
        total_ms = command_started.elapsed().as_millis() as u64,
        outcome = "stopped",
        "stop command completed"
    );
    Ok(())
}

/// Ajusta el volumen del reproductor (0 silenciado, 100 predeterminado, 150 máximo).
#[poise::command(slash_command, guild_only)]
pub async fn volume(
    ctx: poise::Context<'_, BotData, BotError>,
    #[description = "Nivel de volumen de 0 a 150 (100 = predeterminado)"] level: u16,
) -> Result<(), BotError> {
    let guild_id = command_guild(ctx)?;
    require_same_voice(
        ctx.cache(),
        guild_id,
        ctx.author().id,
        ctx.cache().current_user().id,
    )?;

    let data = ctx.data();
    let lock = data.guild_lock(guild_id).await;
    let _guard = lock.lock().await;
    let applied = set_volume(data, guild_id, level).await?;
    crate::commands::save_guild_playback(data, guild_id).await;
    drop(_guard);

    ctx.send(CreateReply::default().embed(embeds::success(
        "Volumen actualizado",
        format!("El volumen de reproducción es ahora **{applied}** (100 = predeterminado)."),
    )))
    .await?;
    Ok(())
}

/// Pausa la pista actual.
#[poise::command(slash_command, guild_only)]
pub async fn pause(ctx: poise::Context<'_, BotData, BotError>) -> Result<(), BotError> {
    let guild_id = command_guild(ctx)?;
    require_same_voice(
        ctx.cache(),
        guild_id,
        ctx.author().id,
        ctx.cache().current_user().id,
    )?;

    let data = ctx.data();
    let lock = data.guild_lock(guild_id).await;
    let _guard = lock.lock().await;
    let changed = set_paused(data, guild_id, true).await?;
    drop(_guard);

    let (title, description) = if changed {
        ("Reproducción en pausa", "La pista actual está en pausa.")
    } else {
        ("Ya está en pausa", "El reproductor ya está en pausa.")
    };
    ctx.send(CreateReply::default().embed(embeds::info(title, description)))
        .await?;
    Ok(())
}

/// Reanuda una pista pausada.
#[poise::command(slash_command, guild_only)]
pub async fn resume(ctx: poise::Context<'_, BotData, BotError>) -> Result<(), BotError> {
    let guild_id = command_guild(ctx)?;
    require_same_voice(
        ctx.cache(),
        guild_id,
        ctx.author().id,
        ctx.cache().current_user().id,
    )?;

    let data = ctx.data();
    let lock = data.guild_lock(guild_id).await;
    let _guard = lock.lock().await;
    let changed = set_paused(data, guild_id, false).await?;
    drop(_guard);

    let (title, description) = if changed {
        (
            "Reproducción reanudada",
            "La pista actual se está reproduciendo de nuevo.",
        )
    } else {
        (
            "Ya se está reproduciendo",
            "El reproductor no está en pausa.",
        )
    };
    ctx.send(CreateReply::default().embed(embeds::info(title, description)))
        .await?;
    Ok(())
}

/// Busca una posición en la pista actual: absoluta (90, 01:30) o relativa (+15, -30).
#[poise::command(slash_command, guild_only)]
pub async fn seek(
    ctx: poise::Context<'_, BotData, BotError>,
    #[description = "Posición absoluta (90, 01:30) o relativa (+15, -30)"] position: String,
) -> Result<(), BotError> {
    let guild_id = command_guild(ctx)?;
    require_same_voice(
        ctx.cache(),
        guild_id,
        ctx.author().id,
        ctx.cache().current_user().id,
    )?;

    let data = ctx.data();
    let lock = data.guild_lock(guild_id).await;
    let _guard = lock.lock().await;
    let player_ctx = crate::playback::ops::require_player(data, guild_id)?;
    let player = player_ctx
        .get_player()
        .await
        .map_err(|error| BotError::Lavalink(error.to_string()))?;
    let current_ms = player.state.position;
    let track = player.track.ok_or(BotError::NoActivePlayer)?;
    let target = crate::playback::ops::resolve_seek_input(
        &position,
        current_ms,
        track.info.is_seekable,
        track.info.is_stream,
        track.info.length,
    )?;
    let applied = crate::playback::ops::seek_to(data, guild_id, target).await?;
    drop(_guard);

    ctx.send(CreateReply::default().embed(embeds::success(
        "Posición actualizada",
        format!("Saltaste a {}", crate::utils::format_duration_ms(applied)),
    )))
    .await?;
    Ok(())
}

/// Reinicia la pista actual desde el principio.
#[poise::command(slash_command, guild_only)]
pub async fn replay(ctx: poise::Context<'_, BotData, BotError>) -> Result<(), BotError> {
    let guild_id = command_guild(ctx)?;
    require_same_voice(
        ctx.cache(),
        guild_id,
        ctx.author().id,
        ctx.cache().current_user().id,
    )?;

    let data = ctx.data();
    let lock = data.guild_lock(guild_id).await;
    let _guard = lock.lock().await;
    let player_ctx = crate::playback::ops::require_player(data, guild_id)?;
    let player = player_ctx
        .get_player()
        .await
        .map_err(|error| BotError::Lavalink(error.to_string()))?;
    let current_ms = player.state.position;
    let track = player.track.ok_or(BotError::NoActivePlayer)?;
    let title = track.info.title.clone();
    let target = crate::playback::ops::resolve_seek_input(
        "0",
        current_ms,
        track.info.is_seekable,
        track.info.is_stream,
        track.info.length,
    )?;
    let applied = crate::playback::ops::seek_to(data, guild_id, target).await?;
    drop(_guard);

    ctx.send(CreateReply::default().embed(embeds::success(
        "Pista reiniciada",
        format!(
            "**{title}** vuelve a reproducirse desde el inicio ({}).",
            crate::utils::format_duration_ms(applied)
        ),
    )))
    .await?;
    Ok(())
}

/// Vuelve a reproducir la pista anterior del historial de este servidor.
#[poise::command(slash_command, guild_only)]
pub async fn previous(ctx: poise::Context<'_, BotData, BotError>) -> Result<(), BotError> {
    let guild_id = command_guild(ctx)?;
    crate::commands::require_dj(ctx, guild_id).await?;
    require_same_voice(
        ctx.cache(),
        guild_id,
        ctx.author().id,
        ctx.cache().current_user().id,
    )?;

    let data = ctx.data();
    let lock = data.guild_lock(guild_id).await;
    let _guard = lock.lock().await;
    let player_ctx = crate::playback::ops::require_player(data, guild_id)?;
    let player = player_ctx
        .get_player()
        .await
        .map_err(|error| BotError::Lavalink(error.to_string()))?;
    let current = player
        .track
        .as_ref()
        .map(|track| track.info.identifier.as_str());

    let identifier = {
        let session = data.guild_states.session(guild_id.get());
        let details = session.details.lock().await;
        previous_identifier(&details.recent_identifiers, current)
    };
    let Some(identifier) = identifier else {
        drop(_guard);
        ctx.send(CreateReply::default().embed(embeds::error(
            "Sin pista anterior",
            "No hay ninguna pista anterior en el historial de este servidor.",
        )))
        .await?;
        return Ok(());
    };

    // An identifier that cannot be classified behaves like an empty load.
    let loaded = match previous_query(&identifier) {
        Some(query) => load_tracks(&data.lavalink, guild_id.get(), &query).await?,
        None => LoadedTracks::Empty,
    };
    let track = match loaded {
        LoadedTracks::Single(track) | LoadedTracks::SearchResult(track) => Some(track),
        LoadedTracks::Playlist { tracks, .. } => tracks.into_iter().next(),
        LoadedTracks::Empty => None,
    };
    let Some(mut track) = track else {
        drop(_guard);
        ctx.send(CreateReply::default().embed(embeds::error(
            "Sin pista anterior",
            "No se pudo volver a cargar la pista anterior; puede que ya no esté disponible.",
        )))
        .await?;
        return Ok(());
    };

    let title = track.info.title.clone();
    track.user_data = Some(serde_json::json!({
        "requester": ctx.author().name.clone(),
        "requester_id": ctx.author().id.get().to_string(),
    }));
    let queue_ref = player_ctx.get_queue();
    // No `.await` between pushing and skipping: the details lock is taken
    // first so the track cannot end (and TrackStart run) in the middle, which
    // would let `skip` jump over the replayed track instead of starting it.
    let session = data.guild_states.session(guild_id.get());
    let mut details = session.details.lock().await;
    queue_ref
        .push_to_front(track)
        .map_err(|error| BotError::Lavalink(error.to_string()))?;
    forget_previous(&mut details.recent_identifiers, &identifier);
    player_ctx
        .skip()
        .map_err(|error| BotError::Track(error.to_string()))?;
    session.autoplay.cancel();
    details.bump_control_generation();
    drop(details);
    drop(_guard);

    ctx.send(CreateReply::default().embed(embeds::success(
        "Pista anterior",
        format!(
            "Reproduciendo de nuevo **{}**.",
            crate::utils::truncate(&title, 80)
        ),
    )))
    .await?;
    Ok(())
}

/// Muestra la pista actual, posición, volumen, modo de repetición y filtro.
#[poise::command(slash_command, guild_only)]
pub async fn now_playing(ctx: poise::Context<'_, BotData, BotError>) -> Result<(), BotError> {
    let guild_id = command_guild(ctx)?;
    let data = ctx.data();
    let view = now_playing::collect_view(data, guild_id).await?;
    let rows = crate::ui::components::control_rows(guild_id.get(), view.generation, view.paused);

    ctx.send(
        CreateReply::default()
            .embed(now_playing::build(&view))
            .components(rows),
    )
    .await?;
    Ok(())
}

/// Establece el modo de repetición del servidor: off, track o queue.
#[poise::command(slash_command, guild_only)]
pub async fn loop_mode(
    ctx: poise::Context<'_, BotData, BotError>,
    #[description = "Modo de repetición: off, track o queue"]
    #[autocomplete = "crate::autocomplete::loop_mode"]
    mode: String,
) -> Result<(), BotError> {
    let guild_id = command_guild(ctx)?;
    let parsed = LoopMode::parse(&mode).ok_or_else(|| BotError::InvalidLoopMode(mode.clone()))?;
    require_same_voice(
        ctx.cache(),
        guild_id,
        ctx.author().id,
        ctx.cache().current_user().id,
    )?;

    let data = ctx.data();
    let lock = data.guild_lock(guild_id).await;
    let _guard = lock.lock().await;
    let player_ctx = crate::playback::ops::require_player(data, guild_id)?;
    let player = player_ctx
        .get_player()
        .await
        .map_err(|error| BotError::Lavalink(error.to_string()))?;
    let current = player.track.clone();
    let queue_ref = player_ctx.get_queue();
    let mut queued = queue_ref
        .get_queue()
        .await
        .map_err(|error| BotError::Lavalink(error.to_string()))?;

    // Remove any injected copies left by a previous mode before applying the
    // new one. This keeps the user's real queue authoritative.
    let removed = strip_loop_markers(&mut queued);
    if removed > 0 {
        queue_ref
            .replace(queued.clone())
            .map_err(|error| BotError::Lavalink(error.to_string()))?;
    }

    let session = data.guild_states.session(guild_id.get());
    session.loop_control.set_mode(parsed);

    if current.is_none() {
        session.loop_control.set_mode(LoopMode::Off);
        return Err(BotError::NoActivePlayer);
    }

    match parsed {
        LoopMode::Off => session.loop_control.clear_snapshot(),
        LoopMode::Track => {
            let track = current.as_ref().ok_or(BotError::NoActivePlayer)?;
            // Buffer enough copies to cover the window between Lavalink's
            // automatic advance and this handler's replenishment.
            for _ in 0..TRACK_LOOP_BUFFER {
                queue_ref
                    .push_to_front(loop_copy(track))
                    .map_err(|error| BotError::Lavalink(error.to_string()))?;
            }
        }
        LoopMode::Queue => {
            let cycle = build_queue_cycle(current.as_ref(), &queued);
            session.loop_control.set_snapshot(cycle.clone());
            queue_ref
                .append(cycle.clone())
                .map_err(|error| BotError::Lavalink(error.to_string()))?;
            queue_ref
                .append(cycle)
                .map_err(|error| BotError::Lavalink(error.to_string()))?;
        }
    }

    let mut details = session.details.lock().await;
    details.bump_control_generation();
    drop(details);
    crate::commands::save_guild_playback(data, guild_id).await;
    drop(_guard);

    ctx.send(CreateReply::default().embed(embeds::success(
        "Modo de repetición actualizado",
        format!("El modo de repetición es ahora **{}**.", parsed.as_str()),
    )))
    .await?;
    Ok(())
}
