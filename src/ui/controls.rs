//! Component interaction handler for Now Playing controls.
//!
//! Every control carries the guild id and a generation number. The generation
//! is bumped on any transition that changes the current track, so old buttons
//! cannot trigger a second skip or operate on a different session.

use std::sync::Arc;
use std::time::Duration;

use serenity::all::{
    ComponentInteraction, ComponentInteractionDataKind, Context, CreateInteractionResponse,
    CreateInteractionResponseMessage, EditInteractionResponse,
};
use serenity::model::id::GuildId;

use crate::error::BotError;
use crate::playback::ops::{
    require_player, require_same_voice, seek_to, set_paused, set_volume, MAX_VOLUME, MIN_VOLUME,
};
use crate::playback::seek::{resolve_request, validate_seek_target, SeekRequest};
use crate::queue::page_count;
use crate::state::{BotData, GuildSession};
use crate::ui::components::{
    control_rows, parse_control_custom_id, parse_queue_custom_id, queue_target_page, ControlOp,
};
use crate::ui::embeds;
use crate::ui::now_playing;

const PREFIX: &str = "discordbot:";
/// Prefix carried by buttons published before the rename; still honored.
const LEGACY_PREFIX: &str = "wavemelo:";
const VOLUME_STEP: u16 = 10;

/// Compute the next bot-facing volume for a step operation.
pub fn next_volume(current: u16, op: ControlOp) -> u16 {
    let current = current.clamp(MIN_VOLUME, MAX_VOLUME);
    match op {
        ControlOp::VolumeUp => current.saturating_add(VOLUME_STEP).min(MAX_VOLUME),
        ControlOp::VolumeDown => current.saturating_sub(VOLUME_STEP),
        _ => current,
    }
}

/// Handle a component interaction. IDs from other applications are ignored.
pub async fn handle_component(
    ctx: &Context,
    component: &ComponentInteraction,
    data: &BotData,
) -> Result<(), BotError> {
    let raw = component.data.custom_id.as_str();
    if raw.starts_with("discordbot:queue:") || raw.starts_with("wavemelo:queue:") {
        return handle_queue_page(ctx, component, data).await;
    }
    if raw.starts_with("discordbot:search:") || raw.starts_with("wavemelo:search:") {
        return handle_search_select(ctx, component, data).await;
    }
    if !raw.starts_with(PREFIX) && !raw.starts_with(LEGACY_PREFIX) {
        return Ok(());
    }

    let locale = crate::commands::guild_locale(data, component.guild_id);
    let (target_guild, generation, op) = match parse_control_custom_id(raw) {
        Ok(parsed) => parsed,
        Err(error) => {
            reject(ctx, component, error.user_message_for(locale)).await;
            return Ok(());
        }
    };

    let Some(guild_id) = component.guild_id else {
        reject(
            ctx,
            component,
            crate::i18n::error_text(locale, crate::i18n::ErrorKey::NotInGuild),
        )
        .await;
        return Ok(());
    };
    if guild_id.get() != target_guild {
        reject(
            ctx,
            component,
            crate::i18n::error_text(locale, crate::i18n::ErrorKey::WrongGuild),
        )
        .await;
        return Ok(());
    }

    let Some(session) = data.guild_states.existing_session(guild_id.get()) else {
        reject(
            ctx,
            component,
            BotError::StaleControl.user_message_for(locale),
        )
        .await;
        return Ok(());
    };
    let current_generation = session.details.lock().await.control_generation();
    if current_generation != generation {
        reject(
            ctx,
            component,
            BotError::StaleControl.user_message_for(locale),
        )
        .await;
        return Ok(());
    }

    let bot_id = ctx.cache.current_user().id;
    if let Err(error) = require_same_voice(&ctx.cache, guild_id, component.user.id, bot_id) {
        reject(ctx, component, error.user_message_for(locale)).await;
        return Ok(());
    }

    if matches!(op, ControlOp::Skip | ControlOp::Stop) {
        let dj_role = data.settings.get(guild_id.get()).dj_role;
        let allowed = dj_role.is_none()
            || component.member.as_ref().is_some_and(|member| {
                ctx.cache
                    .guild(guild_id)
                    .is_some_and(|guild| crate::dj::is_dj(&guild, member, dj_role))
            });
        if !allowed {
            reject(ctx, component, BotError::NotDj.user_message_for(locale)).await;
            return Ok(());
        }
    }

    // Acknowledge before remote work so Discord never times out the interaction.
    component
        .create_response(&ctx.http, CreateInteractionResponse::Acknowledge)
        .await?;

    let lock = data.guild_lock(guild_id).await;
    let outcome = {
        let _guard = lock.lock().await;
        // Re-validate under the lock: a concurrent click may have advanced
        // the generation between the pre-check and lock acquisition.
        let current = session.details.lock().await.control_generation();
        if current != generation {
            Err(BotError::StaleControl)
        } else {
            apply(data, guild_id, &session, generation, op).await
        }
    };
    drop(lock);

    let builder = match outcome {
        Ok(builder) => builder,
        Err(BotError::StaleControl) => {
            // A concurrent interaction already refreshed this message.
            return Ok(());
        }
        Err(error) => EditInteractionResponse::new()
            .embed(embeds::error(
                "Error en el control",
                error.user_message_for(locale),
            ))
            .components(Vec::new()),
    };
    if let Err(error) = component.edit_response(&ctx.http, builder).await {
        tracing::warn!(error = ?error, "failed to update component response");
    }
    Ok(())
}

/// Render a queue page from a navigation button. Read-only; no voice gate.
async fn handle_queue_page(
    ctx: &Context,
    component: &ComponentInteraction,
    data: &BotData,
) -> Result<(), BotError> {
    let locale = crate::commands::guild_locale(data, component.guild_id);
    let (target_guild, action, rendered_page) =
        match parse_queue_custom_id(&component.data.custom_id) {
            Ok(parsed) => parsed,
            Err(error) => {
                reject(ctx, component, error.user_message_for(locale)).await;
                return Ok(());
            }
        };
    let Some(guild_id) = component.guild_id else {
        reject(
            ctx,
            component,
            crate::i18n::error_text(locale, crate::i18n::ErrorKey::NotInGuild),
        )
        .await;
        return Ok(());
    };
    if guild_id.get() != target_guild {
        reject(
            ctx,
            component,
            crate::i18n::error_text(locale, crate::i18n::ErrorKey::WrongGuild),
        )
        .await;
        return Ok(());
    }

    component
        .create_response(&ctx.http, CreateInteractionResponse::Acknowledge)
        .await?;

    let builder = match crate::commands::queue::collect_snapshot(data, guild_id).await {
        Ok(snapshot) => {
            // Resolve navigation against the freshly collected page count so a
            // queue that shrank since render never lands out of bounds.
            let pages = page_count(snapshot.total) as u64;
            let requested = queue_target_page(action, rendered_page, pages);
            let requested = usize::try_from(requested).unwrap_or(usize::MAX);
            let (embed, rows) =
                crate::commands::queue::render_page_for(&snapshot, requested, guild_id.get());
            EditInteractionResponse::new().embed(embed).components(rows)
        }
        Err(error) => EditInteractionResponse::new()
            .embed(embeds::error(
                "Cola no disponible",
                error.user_message_for(locale),
            ))
            .components(Vec::new()),
    };
    if let Err(error) = component.edit_response(&ctx.http, builder).await {
        tracing::warn!(error = ?error, "failed to update queue page");
    }
    Ok(())
}

/// Enqueue the track chosen from a `/search` select menu.
async fn handle_search_select(
    ctx: &Context,
    component: &ComponentInteraction,
    data: &BotData,
) -> Result<(), BotError> {
    let locale = crate::commands::guild_locale(data, component.guild_id);
    let target_guild = match crate::ui::search::parse_search_custom_id(&component.data.custom_id) {
        Ok(guild) => guild,
        Err(error) => {
            reject(ctx, component, error.user_message_for(locale)).await;
            return Ok(());
        }
    };
    let Some(guild_id) = component.guild_id else {
        reject(
            ctx,
            component,
            crate::i18n::error_text(locale, crate::i18n::ErrorKey::NotInGuild),
        )
        .await;
        return Ok(());
    };
    if guild_id.get() != target_guild {
        reject(
            ctx,
            component,
            crate::i18n::error_text(locale, crate::i18n::ErrorKey::WrongGuild),
        )
        .await;
        return Ok(());
    }
    let ComponentInteractionDataKind::StringSelect { values } = &component.data.kind else {
        reject(
            ctx,
            component,
            crate::i18n::error_text(locale, crate::i18n::ErrorKey::InvalidSelection),
        )
        .await;
        return Ok(());
    };
    let Some((_index, target)) = values
        .first()
        .and_then(|value| crate::ui::search::parse_option_value(value))
    else {
        reject(
            ctx,
            component,
            crate::i18n::error_text(locale, crate::i18n::ErrorKey::InvalidSelection),
        )
        .await;
        return Ok(());
    };
    // Bind the id first: the cache guard is not Send across the await.
    let bot_id = ctx.cache.current_user().id;
    let channel_id = match require_same_voice(&ctx.cache, guild_id, component.user.id, bot_id) {
        Ok(channel) => channel,
        Err(error) => {
            reject(ctx, component, error.user_message_for(locale)).await;
            return Ok(());
        }
    };

    component
        .create_response(&ctx.http, CreateInteractionResponse::Acknowledge)
        .await?;

    let lock = data.guild_lock(guild_id).await;
    let outcome = {
        let _guard = lock.lock().await;
        match crate::audio::query::classify(&target) {
            Ok(query) => {
                match crate::audio::voice::ensure_player_context(ctx, data, guild_id, channel_id)
                    .await
                {
                    Ok(player_ctx) => {
                        match crate::audio::loader::load_tracks(
                            &data.lavalink,
                            guild_id.get(),
                            &query,
                        )
                        .await
                        {
                            Ok(
                                crate::audio::loader::LoadedTracks::Single(track)
                                | crate::audio::loader::LoadedTracks::SearchResult(track),
                            ) => {
                                let requester_id = component.user.id.get().to_string();
                                crate::commands::play::enqueue_track(
                                    &player_ctx,
                                    track,
                                    &component.user.name,
                                    &requester_id,
                                    crate::commands::play::QueueSlot::Back,
                                )
                                .await
                            }
                            Ok(_) => Err(BotError::Message(
                                "Esa pista ya no está disponible.".to_owned(),
                            )),
                            Err(error) => Err(error),
                        }
                    }
                    Err(error) => Err(error),
                }
            }
            Err(error) => Err(error),
        }
    };
    drop(lock);

    let builder = match outcome {
        Ok(crate::commands::play::EnqueueOutcome::Started) => EditInteractionResponse::new().embed(
            embeds::success("Reproduciendo", "La pista elegida está sonando."),
        ),
        Ok(crate::commands::play::EnqueueOutcome::Queued) => {
            EditInteractionResponse::new().embed(embeds::success(
                "Pista añadida a la cola",
                "La pista elegida se añadió a la cola.",
            ))
        }
        Ok(crate::commands::play::EnqueueOutcome::Full) => {
            EditInteractionResponse::new().embed(embeds::error(
                "La cola está llena",
                "Espera a que se reproduzcan algunas pistas.",
            ))
        }
        Err(error) => EditInteractionResponse::new().embed(embeds::error(
            "No se pudo añadir la pista",
            error.user_message_for(locale),
        )),
    };
    if let Err(error) = component
        .edit_response(&ctx.http, builder.components(Vec::new()))
        .await
    {
        tracing::warn!(error = ?error, "failed to update search response");
    }
    Ok(())
}

/// Reject an interaction with a short private explanation.
async fn reject(ctx: &Context, component: &ComponentInteraction, message: &str) {
    let response = CreateInteractionResponse::Message(
        CreateInteractionResponseMessage::new()
            .content(message)
            .ephemeral(true),
    );
    if let Err(error) = component.create_response(&ctx.http, response).await {
        tracing::warn!(error = ?error, "failed to reject component interaction");
    }
}

/// Invalidate all previously issued controls and return the new generation.
async fn bump(session: &GuildSession) -> u64 {
    let mut details = session.details.lock().await;
    details.bump_control_generation();
    details.control_generation()
}

/// Apply one control while the guild lock is held by the caller.
async fn apply(
    data: &BotData,
    guild_id: GuildId,
    session: &Arc<GuildSession>,
    generation: u64,
    op: ControlOp,
) -> Result<EditInteractionResponse, BotError> {
    match op {
        ControlOp::PauseResume => {
            let player = require_player(data, guild_id)?;
            let current = player
                .get_player()
                .await
                .map_err(|error| BotError::Lavalink(error.to_string()))?;
            if current.track.is_none() {
                return Err(BotError::NoActivePlayer);
            }
            let changed = set_paused(data, guild_id, !current.paused).await?;
            let current_generation = if changed {
                bump(session).await
            } else {
                generation
            };
            let view = now_playing::collect_view(data, guild_id).await?;
            Ok(EditInteractionResponse::new()
                .embed(now_playing::build(&view))
                .components(control_rows(
                    guild_id.get(),
                    current_generation,
                    view.paused,
                )))
        }
        ControlOp::VolumeUp | ControlOp::VolumeDown => {
            let target = next_volume(
                {
                    let player = require_player(data, guild_id)?;
                    player
                        .get_player()
                        .await
                        .map_err(|error| BotError::Lavalink(error.to_string()))?
                        .volume
                },
                op,
            );
            set_volume(data, guild_id, target).await?;
            crate::commands::save_guild_playback(data, guild_id).await;
            let view = now_playing::collect_view(data, guild_id).await?;
            Ok(EditInteractionResponse::new()
                .embed(now_playing::build(&view))
                .components(control_rows(guild_id.get(), generation, view.paused)))
        }
        ControlOp::SeekBack | ControlOp::SeekForward => {
            let player = require_player(data, guild_id)?;
            let current = player
                .get_player()
                .await
                .map_err(|error| BotError::Lavalink(error.to_string()))?;
            let position = current.state.position;
            let track = current.track.as_ref().ok_or(BotError::NoActivePlayer)?;
            let request = match op {
                ControlOp::SeekForward => SeekRequest::Forward(Duration::from_secs(10)),
                _ => SeekRequest::Backward(Duration::from_secs(10)),
            };
            let target = resolve_request(request, position);
            let target = validate_seek_target(
                Duration::from_millis(target),
                track.info.is_seekable,
                track.info.is_stream,
                track.info.length,
            )
            .map_err(|error| BotError::InvalidSeek(format!("{error:?}")))?;
            seek_to(data, guild_id, target).await?;
            let view = now_playing::collect_view(data, guild_id).await?;
            Ok(EditInteractionResponse::new()
                .embed(now_playing::build(&view))
                .components(control_rows(guild_id.get(), generation, view.paused)))
        }
        ControlOp::Skip => {
            let player = require_player(data, guild_id)?;
            player
                .skip()
                .map_err(|error| BotError::Lavalink(error.to_string()))?;
            bump(session).await;
            Ok(EditInteractionResponse::new()
                .embed(embeds::success(
                    "Pista saltada",
                    "Reproduciendo la siguiente pista de la cola.",
                ))
                .components(Vec::new()))
        }
        ControlOp::Stop => {
            let player = require_player(data, guild_id)?;
            player
                .get_queue()
                .clear()
                .map_err(|error| BotError::Lavalink(error.to_string()))?;
            player
                .stop_now()
                .await
                .map_err(|error| BotError::Lavalink(error.to_string()))?;
            bump(session).await;
            Ok(EditInteractionResponse::new()
                .embed(embeds::success(
                    "Reproducción detenida",
                    "Cola vaciada. Usa /leave para desconectarte.",
                ))
                .components(Vec::new()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{next_volume, MAX_VOLUME, MIN_VOLUME};
    use crate::ui::components::ControlOp;

    #[test]
    fn volume_steps_stay_inside_the_supported_range() {
        assert_eq!(next_volume(100, ControlOp::VolumeUp), 110);
        assert_eq!(next_volume(100, ControlOp::VolumeDown), 90);
        assert_eq!(next_volume(MAX_VOLUME, ControlOp::VolumeUp), MAX_VOLUME);
        assert_eq!(next_volume(MIN_VOLUME, ControlOp::VolumeDown), MIN_VOLUME);
        assert_eq!(next_volume(1000, ControlOp::VolumeUp), MAX_VOLUME);
        assert_eq!(next_volume(100, ControlOp::Skip), 100);
    }
}
