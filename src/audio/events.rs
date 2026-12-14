use lavalink_rs::model::events::{
    PlayerUpdate, Ready, TrackEnd, TrackEndReason, TrackException, TrackStart, TrackStuck,
    WebSocketClosed,
};
use lavalink_rs::model::track::TrackData;
use lavalink_rs::prelude::LavalinkClient;
use serenity::client::FullEvent;

use crate::audio::looping::{
    has_queue_cycle_marker, loop_copy, strip_loop_markers, track_loop_deficit, TRACK_LOOP_BUFFER,
};
use crate::playlists::SavedTrack;
use crate::state::{BotData, GuildStateRegistry, LoopMode};

/// Owned, `'static` future returned by every Lavalink event handler.
///
/// Handlers must clone any data they need out of the borrowed event before
/// constructing the future, because `Events` stores plain function pointers
/// returning `BoxFuture<'static, ()>`.
type HandlerFuture = std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>>;

/// Lavalink session ready. Nothing to do beyond logging.
pub fn on_ready(_client: LavalinkClient, session_id: String, event: &Ready) -> HandlerFuture {
    let resumed = event.resumed;
    Box::pin(async move {
        tracing::info!(
            session_id = %session_id,
            resumed = resumed,
            "lavalink session ready"
        );
    })
}

/// A track started playing on the Lavalink node.
pub fn on_track_start(
    client: LavalinkClient,
    _session_id: String,
    event: &TrackStart,
) -> HandlerFuture {
    let guild_id = event.guild_id.0;
    let title = event.track.info.title.clone();
    let identifier = event.track.info.identifier.clone();
    let requester_key = requester_key(&event.track);
    let artist = event.track.info.author.clone();
    let duration_ms = event.track.info.length;
    let track = event.track.clone();
    Box::pin(async move {
        tracing::info!(
            event = "track_start",
            guild_id = %guild_id,
            title = %title,
            "track started"
        );
        if let Ok(registry) = client.data::<GuildStateRegistry>() {
            // Remember who asked for what: the aggregate is written once,
            // when the track ends.
            if let (Some(stats), Some(key)) = (registry.stats(), requester_key) {
                stats.begin(
                    guild_id,
                    key,
                    artist,
                    duration_ms,
                    std::time::Instant::now(),
                );
            }
            let session = registry.session(guild_id);
            let mut details = session.details.lock().await;
            details.remember_track(title);
            details.remember_identifier(identifier);
            details.idle_generation = details.idle_generation.wrapping_add(1);
            details.bump_control_generation();
            drop(details);
            // Persist what is playing now so a restart can restore it.
            save_snapshot(&client, &registry, guild_id, &track).await;
            // A track started: re-evaluate the idle countdown.
            if let Some(deps) = crate::audio::idle::IdleDeps::from_registry(&client, &registry) {
                crate::audio::idle::refresh(deps, guild_id).await;
            }
        }
    })
}

/// Aggregation key for the track's requester: the stable user id when the
/// metadata has one, falling back to the display name for older tracks.
fn requester_key(track: &TrackData) -> Option<String> {
    let data = track.user_data.as_ref();
    let id = data
        .and_then(|data| data.get("requester_id"))
        .and_then(serde_json::Value::as_str);
    let name = data
        .and_then(|data| data.get("requester"))
        .and_then(serde_json::Value::as_str);
    crate::stats::user_key(id, name)
}

/// Store the current track plus the remaining queue for restart recovery.
///
/// Internal loop copies are stripped from the queue so a restored session has
/// no duplicated entries. A read or write failure only logs a warning: it must
/// never interrupt playback.
async fn save_snapshot(
    client: &LavalinkClient,
    registry: &GuildStateRegistry,
    guild_id: u64,
    current: &TrackData,
) {
    let Some(store) = registry.sessions() else {
        return;
    };
    let mut tracks = vec![SavedTrack::from_track(current)];
    if let Some(player_ctx) = client.get_player_context(guild_id) {
        match player_ctx.get_queue().get_queue().await {
            Ok(mut queue) => {
                strip_loop_markers(&mut queue);
                tracks.extend(queue.iter().map(|item| SavedTrack::from_track(&item.track)));
            }
            Err(error) => tracing::warn!(
                guild_id = %guild_id,
                error = %error,
                "failed to read queue while saving session snapshot"
            ),
        }
    }
    if let Err(error) = store.save(guild_id, tracks, crate::sessions::now_secs()) {
        tracing::warn!(
            guild_id = %guild_id,
            error = %error,
            "failed to persist session snapshot"
        );
    }
}

/// A track ended.
///
/// Lavalink's own queue owner reacts to this event by popping the next entry,
/// so this handler must never start a track itself. Repeat replenishment is
/// therefore expressed as "top the queue back up" rather than "queue this
/// track again": the deficit is derived from the queue Lavalink has already
/// advanced, which makes a duplicate or reordered `TrackEnd` harmless instead
/// of an extra queued copy.
pub fn on_track_end(
    client: LavalinkClient,
    _session_id: String,
    event: &TrackEnd,
) -> HandlerFuture {
    let guild_id = event.guild_id.0;
    let reason = event.reason.clone();
    let track = event.track.clone();
    Box::pin(async move {
        tracing::info!(
            event = "track_end",
            guild_id = %guild_id,
            reason = ?reason,
            "track ended"
        );

        let Ok(registry) = client.data::<GuildStateRegistry>() else {
            return;
        };
        // Fold the finished track into its user's stats before any early
        // return: leaving the guild must not lose the play.
        if let Some(stats) = registry.stats() {
            let finished = reason == TrackEndReason::Finished;
            match stats.finish(guild_id, std::time::Instant::now(), finished) {
                Ok(Some(updated)) => tracing::debug!(
                    guild_id = %guild_id,
                    tracks_played = updated.tracks_played,
                    "listening stats recorded"
                ),
                Ok(None) => {}
                Err(error) => tracing::warn!(
                    guild_id = %guild_id,
                    error = %error,
                    "failed to persist listening stats"
                ),
            }
        }
        let Some(session) = registry.existing_session(guild_id) else {
            return;
        };

        // Loop replenishment only applies to natural ends; the idle refresh
        // below applies to every end reason (including manual stops).
        if reason == TrackEndReason::Finished {
            if let Some(player_ctx) = client.get_player_context(guild_id) {
                let queue = player_ctx.get_queue();
                let data = track.user_data.as_ref();
                match session.loop_control.mode() {
                    LoopMode::Off => {}
                    LoopMode::Track => {
                        // Lavalink has already popped the finished copy, so the
                        // front of the queue now shows how many copies remain.
                        match queue.get_queue().await {
                            Ok(queued) => {
                                let deficit = track_loop_deficit(&queued, TRACK_LOOP_BUFFER);
                                for _ in 0..deficit {
                                    if let Err(error) = queue.push_to_front(loop_copy(&track)) {
                                        tracing::warn!(
                                            guild_id = %guild_id,
                                            error = %error,
                                            "failed to replenish track loop"
                                        );
                                        break;
                                    }
                                }
                            }
                            Err(error) => tracing::warn!(
                                guild_id = %guild_id,
                                error = %error,
                                "failed to read queue while replenishing track loop"
                            ),
                        }
                    }
                    LoopMode::Queue => {
                        // The final entry of each injected cycle carries the marker.
                        if has_queue_cycle_marker(data) {
                            let cycle = session.loop_control.snapshot();
                            if cycle.is_empty() {
                                tracing::warn!(guild_id = %guild_id, "queue loop snapshot is empty");
                            } else if let Err(error) = queue.append(cycle) {
                                tracing::warn!(guild_id = %guild_id, error = %error, "failed to replenish queue loop");
                            }
                        }
                    }
                }
            }
        }

        // A natural finish with an empty queue may resolve a related track.
        crate::audio::autoplay::maybe_start(&client, &registry, guild_id, &reason, &track).await;

        // Any track end can leave the player idle: re-evaluate the countdown.
        if let Some(deps) = crate::audio::idle::IdleDeps::from_registry(&client, &registry) {
            crate::audio::idle::refresh(deps, guild_id).await;
        }
    })
}

/// The node reported the player state; remember the position for stats.
///
/// Lavalink stops advancing the position while paused, so the last value is
/// a pause-adjusted measure of listening time.
pub fn on_player_update(
    client: LavalinkClient,
    _session_id: String,
    event: &PlayerUpdate,
) -> HandlerFuture {
    let guild_id = event.guild_id.0;
    let position_ms = event.state.position;
    Box::pin(async move {
        if let Ok(registry) = client.data::<GuildStateRegistry>() {
            if let Some(stats) = registry.stats() {
                stats.update_position(guild_id, position_ms);
            }
        }
    })
}

/// A track threw an exception on the Lavalink node.
///
/// Lavalink reports the exception and then decides the track's fate itself: an
/// exception that ends the track is followed by `TrackEndEvent`, and the queue
/// owner advances at that point. This handler therefore only records the
/// failure. Skipping here would race the queue owner and could advance twice.
pub fn on_track_exception(
    _client: LavalinkClient,
    _session_id: String,
    event: &TrackException,
) -> HandlerFuture {
    let guild_id = event.guild_id.0;
    let message = event.exception.message.clone();
    let severity = event.exception.severity.clone();
    let cause = event.exception.cause.clone();
    let identifier = event.track.info.identifier.clone();
    let title = event.track.info.title.clone();
    Box::pin(async move {
        tracing::warn!(
            event = "track_exception",
            guild_id = %guild_id,
            identifier = %identifier,
            title = %title,
            severity = %severity,
            // `cause` distinguishes a decode failure from a load/auth failure,
            // which is the difference between a stream defect and a dead track.
            cause = %cause,
            message = %message,
            "track exception"
        );
    })
}

/// A track got stuck (buffer underrun exceeded threshold).
///
/// Lavaplayer's stuck detector is advisory: it reports the stall and keeps the
/// track loaded so it can resume once audio frames arrive again. Production
/// logs show exactly that recovery (a stuck event followed minutes later by a
/// normal `TrackEnd` with reason `Finished`), which is why this handler must not
/// call `skip()` — doing so would cut a track the node was about to resume and
/// hand the queue a second advance.
pub fn on_track_stuck(
    _client: LavalinkClient,
    _session_id: String,
    event: &TrackStuck,
) -> HandlerFuture {
    let guild_id = event.guild_id.0;
    let threshold = event.threshold_ms;
    let identifier = event.track.info.identifier.clone();
    let title = event.track.info.title.clone();
    Box::pin(async move {
        tracing::warn!(
            event = "track_stuck",
            guild_id = %guild_id,
            identifier = %identifier,
            title = %title,
            threshold_ms = threshold,
            "track stuck; awaiting node-side recovery"
        );
    })
}

/// The audio WebSocket to Discord was closed.
pub fn on_websocket_closed(
    _client: LavalinkClient,
    _session_id: String,
    event: &WebSocketClosed,
) -> HandlerFuture {
    let guild_id = event.guild_id.0;
    let code = event.code;
    let reason = event.reason.clone();
    let by_remote = event.by_remote;
    Box::pin(async move {
        tracing::warn!(
            event = "websocket_closed",
            guild_id = %guild_id,
            code = code,
            reason = %reason,
            by_remote = by_remote,
            "discord voice websocket closed"
        );
    })
}

/// Forward Discord voice gateway events into lavalink-rs.
///
/// lavalink-rs filters voice state updates by its own user ID, accumulates the
/// session ID, endpoint and token per guild, and exposes them through
/// `LavalinkClient::get_connection_info`.
pub async fn handle_voice_event(
    event: &FullEvent,
    ctx: &serenity::client::Context,
    data: &BotData,
    bot_id: serenity::model::id::UserId,
) {
    match event {
        FullEvent::VoiceStateUpdate { new, .. } => {
            let Some(guild_id) = new.guild_id else {
                return;
            };

            data.lavalink.handle_voice_state_update(
                guild_id,
                new.channel_id,
                new.user_id,
                new.session_id.clone(),
            );

            // If the bot itself was forcibly disconnected, drop its player.
            // Other users' disconnects must never touch the bot's player.
            if new.user_id == bot_id
                && new.channel_id.is_none()
                && data.lavalink.get_player_context(guild_id.get()).is_some()
            {
                tracing::info!(guild_id = %guild_id, "bot removed from voice channel");
                if let Some(session) = data.guild_states.existing_session(guild_id.get()) {
                    session.autoplay.cancel();
                }
                if let Err(error) = data.lavalink.delete_player(guild_id.get()).await {
                    tracing::warn!(guild_id = %guild_id, error = %error, "failed to clean up player");
                }
            }

            // Any voice state change may affect the idle countdown.
            let deps = crate::audio::idle::IdleDeps::from_bot_data(data, ctx);
            crate::audio::idle::refresh(deps, guild_id.get()).await;
        }
        FullEvent::VoiceServerUpdate { event } => {
            let Some(guild_id) = event.guild_id else {
                return;
            };
            data.lavalink.handle_voice_server_update(
                guild_id,
                event.token.clone(),
                event.endpoint.clone(),
            );
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::requester_key;
    use lavalink_rs::model::track::TrackData;
    use serde_json::json;

    fn track(user_data: Option<serde_json::Value>) -> TrackData {
        TrackData {
            user_data,
            ..TrackData::default()
        }
    }

    #[test]
    fn stats_keys_prefer_the_user_id_and_fall_back_to_the_name() {
        assert_eq!(
            requester_key(&track(Some(
                json!({ "requester": "ana", "requester_id": "42" })
            ))),
            Some("42".to_owned())
        );
        assert_eq!(
            requester_key(&track(Some(json!({ "requester": "ana" })))),
            Some("ana".to_owned())
        );
        assert_eq!(requester_key(&track(None)), None);
    }
}
