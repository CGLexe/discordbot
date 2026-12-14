//! WebSocket event stream used by Discord Bot Studio.
//!
//! `/api/v1/events` requires the same bearer header as the REST routes (the
//! Studio client is Rust and can set it). After the `hello` event it pushes a
//! `player` event every [`EVENT_INTERVAL`] for each subscribed guild whose
//! [`PlayerDto`] changed.

use std::collections::HashMap;
use std::time::Duration;

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{RawQuery, State};
use axum::response::{IntoResponse, Response};

use super::control::{ApiError, PlayerDto};
use super::ApiState;

/// How often player snapshots are compared and pushed.
pub const EVENT_INTERVAL: Duration = Duration::from_secs(2);

/// Upgrade an authenticated request into an event stream.
///
/// The bearer header is checked by the router middleware before the upgrade,
/// so a browser-style client that cannot set headers is rejected.
pub async fn events(
    State(state): State<ApiState>,
    RawQuery(query): RawQuery,
    upgrade: WebSocketUpgrade,
) -> Response {
    let Some(guilds) = parse_guild_filter(query.as_deref()) else {
        return ApiError::InvalidQuery.into_response();
    };
    upgrade.on_upgrade(move |socket| run(socket, state, guilds))
}

/// Drive one connection until the client leaves or the API shuts down.
async fn run(mut socket: WebSocket, state: ApiState, guilds: Vec<u64>) {
    if socket
        .send(Message::Text(
            hello_message(env!("CARGO_PKG_VERSION")).into(),
        ))
        .await
        .is_err()
    {
        return;
    }

    let mut shutdown = state.shutdown.subscribe();
    if *shutdown.borrow() {
        let _ = socket.send(Message::Close(None)).await;
        return;
    }

    let mut known: HashMap<u64, PlayerDto> = HashMap::new();
    let mut ticker =
        tokio::time::interval_at(tokio::time::Instant::now() + EVENT_INTERVAL, EVENT_INTERVAL);
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

    loop {
        tokio::select! {
            changed = shutdown.changed() => {
                if changed.is_err() || *shutdown.borrow() {
                    let _ = socket.send(Message::Close(None)).await;
                    break;
                }
            }
            incoming = socket.recv() => match incoming {
                Some(Ok(Message::Close(_)) | Err(_)) | None => break,
                Some(Ok(_)) => {}
            },
            _ = ticker.tick() => {
                let targets = if guilds.is_empty() {
                    state.control.guilds_with_player().await.unwrap_or_default()
                } else {
                    guilds.clone()
                };
                for guild in targets {
                    match state.control.player(guild).await {
                        Ok(player) => {
                            let Some(text) = player_message(known.get(&guild), guild, &player)
                            else {
                                continue;
                            };
                            if socket.send(Message::Text(text.into())).await.is_err() {
                                return;
                            }
                            known.insert(guild, player);
                        }
                        // The guild lost its player: forget it so its return is
                        // reported as a change instead of being suppressed.
                        Err(_) => {
                            known.remove(&guild);
                        }
                    }
                }
            }
        }
    }
}

/// `hello` event sent as soon as the socket connects.
#[must_use]
pub fn hello_message(version: &str) -> String {
    serde_json::json!({ "type": "hello", "data": { "version": version } }).to_string()
}

/// `player` event, or `None` when the snapshot did not change.
#[must_use]
pub fn player_message(
    previous: Option<&PlayerDto>,
    guild: u64,
    current: &PlayerDto,
) -> Option<String> {
    if previous == Some(current) {
        return None;
    }
    Some(
        serde_json::json!({
            "type": "player",
            "guild": guild.to_string(),
            "data": current,
        })
        .to_string(),
    )
}

/// Guild ids from a raw query string (`?guild=1&guild=2`).
///
/// Returns `Some(ids)` (empty when no filter was given, meaning every guild
/// with a player) or `None` when a `guild` key carries something that is not
/// a positive integer. A malformed filter is never treated as "no filter",
/// because that would silently widen the subscription.
#[must_use]
pub fn parse_guild_filter(raw: Option<&str>) -> Option<Vec<u64>> {
    let mut guilds = Vec::new();
    for pair in raw.unwrap_or_default().split('&') {
        let Some((key, value)) = pair.split_once('=') else {
            continue;
        };
        if key != "guild" {
            continue;
        }
        let Ok(id) = value.parse::<u64>() else {
            return None;
        };
        if id == 0 {
            return None;
        }
        if !guilds.contains(&id) {
            guilds.push(id);
        }
    }
    Some(guilds)
}

#[cfg(test)]
mod tests {
    use super::{hello_message, parse_guild_filter, player_message};
    use crate::api::control::PlayerDto;

    fn player(title: &str) -> PlayerDto {
        PlayerDto {
            title: title.to_owned(),
            author: "An Artist".to_owned(),
            requester: "listener".to_owned(),
            position_ms: 1000,
            length_ms: Some(4000),
            volume: 100,
            loop_mode: "off".to_owned(),
            filter: "Ninguno".to_owned(),
            paused: false,
            connected: true,
            queued: 0,
        }
    }

    #[test]
    fn hello_event_carries_the_version() {
        let value: serde_json::Value = serde_json::from_str(&hello_message("1.2.3")).expect("JSON");
        assert_eq!(value["type"], "hello");
        assert_eq!(value["data"]["version"], "1.2.3");
    }

    #[test]
    fn player_events_are_only_sent_when_the_dto_changes() {
        let current = player("A Track");
        assert!(player_message(None, 42, &current).is_some());
        assert!(player_message(Some(&current), 42, &current).is_none());

        let changed = player("Another Track");
        let text = player_message(Some(&current), 42, &changed).expect("changed");
        let value: serde_json::Value = serde_json::from_str(&text).expect("JSON");
        assert_eq!(value["type"], "player");
        assert_eq!(value["guild"], "42");
        assert_eq!(value["data"]["title"], "Another Track");
    }

    #[test]
    fn guild_filter_accepts_repeated_ids_without_duplicates() {
        assert_eq!(parse_guild_filter(None), Some(Vec::new()));
        assert_eq!(
            parse_guild_filter(Some("guild=1&guild=2&other=3")),
            Some(vec![1, 2])
        );
        assert_eq!(
            parse_guild_filter(Some("guild=99&guild=99")),
            Some(vec![99])
        );
        assert_eq!(parse_guild_filter(Some("")), Some(Vec::new()));
    }

    #[test]
    fn guild_filter_rejects_malformed_ids() {
        for raw in [
            "guild=abc",
            "guild=0",
            "guild=",
            "guild=-5",
            "guild=1&guild=x",
        ] {
            assert_eq!(parse_guild_filter(Some(raw)), None, "{raw}");
        }
    }

    // The socket loop needs a real WebSocket upgrade over a live connection
    // (hyper provides the `OnUpgrade` extension, which cannot be fabricated in
    // a unit test), so it is not unit-tested here; the pure message builders
    // above are, and the router test covers authentication and query
    // validation up to the upgrade.
}
