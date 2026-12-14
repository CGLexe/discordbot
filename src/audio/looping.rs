//! Helpers for tagged repeat copies that Lavalink's own queue auto-advance plays.

use std::collections::VecDeque;

use lavalink_rs::model::track::TrackData;
use lavalink_rs::player_context::TrackInQueue;
use serde_json::{json, Value};

/// User-data key marking an internally injected track-repeat copy.
pub const LOOP_MARKER: &str = "discordbot_loop";
/// User-data key marking the last track of an injected queue-repeat cycle.
pub const QUEUE_CYCLE_MARKER: &str = "discordbot_queue_cycle";
/// Legacy loop marker written before the rename; recognized when reading.
const LEGACY_LOOP_MARKER: &str = "wavemelo_loop";
/// Legacy queue-cycle marker written before the rename; recognized when reading.
const LEGACY_QUEUE_CYCLE_MARKER: &str = "wavemelo_queue_cycle";

fn marker(user_data: Option<&Value>, key: &str) -> bool {
    user_data
        .and_then(|data| data.get(key))
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

/// Return true when a track is an internal track-repeat copy.
pub fn has_loop_marker(user_data: Option<&Value>) -> bool {
    marker(user_data, LOOP_MARKER) || marker(user_data, LEGACY_LOOP_MARKER)
}

/// Return true when a track ends an internal queue-repeat cycle.
pub fn has_queue_cycle_marker(user_data: Option<&Value>) -> bool {
    marker(user_data, QUEUE_CYCLE_MARKER) || marker(user_data, LEGACY_QUEUE_CYCLE_MARKER)
}

fn with_marker(track: &TrackData, key: &str) -> TrackData {
    let mut copy = track.clone();
    let mut data = copy
        .user_data
        .clone()
        .filter(|value| value.is_object())
        .unwrap_or_else(|| json!({}));
    data[key] = Value::Bool(true);
    copy.user_data = Some(data);
    copy
}

/// Clone a track and mark it as an internal repeat copy.
pub fn tag_loop_copy(track: &TrackData) -> TrackData {
    with_marker(track, LOOP_MARKER)
}

/// Build a queue entry for an internal track-repeat copy.
pub fn loop_copy(track: &TrackData) -> TrackInQueue {
    tag_loop_copy(track).into()
}

/// Build one queue-repeat cycle from the current track and queued entries.
///
/// The final entry is tagged so an event handler can replenish the cycle when
/// it finishes. Existing loop markers are never copied.
pub fn build_queue_cycle(
    current: Option<&TrackData>,
    queued: &VecDeque<TrackInQueue>,
) -> VecDeque<TrackInQueue> {
    let mut cycle = VecDeque::new();
    if let Some(track) = current {
        cycle.push_back(track.clone().into());
    }
    for item in queued {
        let data = item.track.user_data.as_ref();
        if !has_loop_marker(data) && !has_queue_cycle_marker(data) {
            cycle.push_back(item.clone());
        }
    }
    if let Some(last) = cycle.back_mut() {
        last.track = with_marker(&last.track, QUEUE_CYCLE_MARKER);
    }
    cycle
}

/// Number of track-repeat copies kept buffered at the front of the queue.
///
/// Two copies absorb the window between a track ending and this bot observing
/// the event, so repeat mode never falls through to the next real queue entry.
pub const TRACK_LOOP_BUFFER: usize = 2;

/// Count the track-repeat copies at the front of a queue snapshot.
pub fn leading_loop_copies(queued: &VecDeque<TrackInQueue>) -> usize {
    queued
        .iter()
        .take_while(|item| has_loop_marker(item.track.user_data.as_ref()))
        .count()
}

/// Copies that must be pushed to the front to keep track-repeat buffered.
///
/// The deficit is derived from the queue Lavalink has already advanced, which
/// makes replenishment idempotent: a duplicate `TrackEnd` for the same track
/// observes a full buffer and queues nothing, so the queue cannot gain an extra
/// copy per event. This replaces counting markers on the event's own track,
/// which raced with Lavalink's own `pop_front`.
pub fn track_loop_deficit(queued: &VecDeque<TrackInQueue>, buffer: usize) -> usize {
    buffer.saturating_sub(leading_loop_copies(queued))
}

/// Remove both kinds of internal loop markers from a queue snapshot.
pub fn strip_loop_markers(queue: &mut VecDeque<TrackInQueue>) -> usize {
    let before = queue.len();
    queue.retain(|item| {
        let data = item.track.user_data.as_ref();
        !has_loop_marker(data) && !has_queue_cycle_marker(data)
    });
    before - queue.len()
}

#[cfg(test)]
mod tests {
    use super::{
        build_queue_cycle, has_loop_marker, has_queue_cycle_marker, leading_loop_copies, loop_copy,
        strip_loop_markers, tag_loop_copy, track_loop_deficit, LOOP_MARKER, QUEUE_CYCLE_MARKER,
        TRACK_LOOP_BUFFER,
    };
    use lavalink_rs::model::track::TrackData;
    use lavalink_rs::player_context::TrackInQueue;
    use serde_json::json;
    use std::collections::VecDeque;

    fn sample_track(title: &str) -> TrackData {
        let mut track = TrackData {
            encoded: title.to_owned(),
            ..TrackData::default()
        };
        track.info.title = title.to_owned();
        track.info.author = "artist".to_owned();
        track.info.length = 1000;
        track
    }

    #[test]
    fn detects_only_explicit_true_markers() {
        assert!(has_loop_marker(Some(&json!({ LOOP_MARKER: true }))));
        assert!(!has_loop_marker(Some(&json!({ LOOP_MARKER: false }))));
        assert!(!has_loop_marker(Some(&json!({ "other": 1 }))));
        assert!(!has_loop_marker(None));
        assert!(has_queue_cycle_marker(Some(
            &json!({ QUEUE_CYCLE_MARKER: true })
        )));
        assert!(!has_queue_cycle_marker(Some(
            &json!({ QUEUE_CYCLE_MARKER: false })
        )));
        // Markers written before the rename are still recognized.
        assert!(has_loop_marker(Some(&json!({ "wavemelo_loop": true }))));
        assert!(has_queue_cycle_marker(Some(&json!({
            "wavemelo_queue_cycle": true
        }))));
    }

    #[test]
    fn tagging_preserves_requester_metadata() {
        let mut track = sample_track("title");
        track.user_data = Some(json!({"requester": "listener"}));

        let copy = tag_loop_copy(&track);
        let data = copy.user_data.as_ref().unwrap();
        assert_eq!(data["requester"], json!("listener"));
        assert_eq!(data[LOOP_MARKER], json!(true));
    }

    #[test]
    fn queue_cycle_marks_only_its_final_entry() {
        let current = sample_track("current");
        let queued = VecDeque::from(vec![
            TrackInQueue::from(sample_track("next")),
            loop_copy(&sample_track("old-copy")),
        ]);

        let cycle = build_queue_cycle(Some(&current), &queued);
        assert_eq!(cycle.len(), 2);
        assert!(!has_loop_marker(cycle[0].track.user_data.as_ref()));
        assert!(has_queue_cycle_marker(cycle[1].track.user_data.as_ref()));
    }

    #[test]
    fn stripping_removes_both_marker_kinds() {
        let plain: TrackInQueue = sample_track("plain").into();
        let copy = loop_copy(&sample_track("copy"));
        let mut cycle =
            build_queue_cycle(None, &VecDeque::from(vec![sample_track("cycle").into()]));
        let mut queue = VecDeque::from(vec![plain, copy]);
        queue.append(&mut cycle);

        assert_eq!(strip_loop_markers(&mut queue), 2);
        assert_eq!(queue.len(), 1);
    }

    fn looped(n: usize) -> VecDeque<TrackInQueue> {
        (0..n).map(|_| loop_copy(&sample_track("copy"))).collect()
    }

    #[test]
    fn leading_loop_copies_counts_only_the_front_run() {
        let mut queue = looped(2);
        queue.push_back(sample_track("real").into());
        queue.push_back(loop_copy(&sample_track("later")));

        // The trailing copy must not count: only the front run is buffered
        // playback capacity for the current track.
        assert_eq!(leading_loop_copies(&queue), 2);
        assert_eq!(leading_loop_copies(&VecDeque::new()), 0);
        assert_eq!(
            leading_loop_copies(&VecDeque::from(vec![sample_track("real").into()])),
            0
        );
    }

    #[test]
    fn track_loop_deficit_refills_to_the_buffer() {
        assert_eq!(track_loop_deficit(&looped(0), TRACK_LOOP_BUFFER), 2);
        assert_eq!(track_loop_deficit(&looped(1), TRACK_LOOP_BUFFER), 1);
        assert_eq!(track_loop_deficit(&looped(2), TRACK_LOOP_BUFFER), 0);
        // A surplus is never negative, and never requests removals.
        assert_eq!(track_loop_deficit(&looped(5), TRACK_LOOP_BUFFER), 0);
    }

    #[test]
    fn track_loop_replenishment_is_idempotent() {
        // Sequential TrackEnd handling: each replenishment must converge on the
        // buffer instead of growing the queue. This is the regression guard for
        // the double-advance bug, where a duplicate event added a second copy.
        let mut queue = looped(TRACK_LOOP_BUFFER);
        for _ in 0..5 {
            let deficit = track_loop_deficit(&queue, TRACK_LOOP_BUFFER);
            for _ in 0..deficit {
                queue.push_front(loop_copy(&sample_track("copy")));
            }
            assert_eq!(leading_loop_copies(&queue), TRACK_LOOP_BUFFER);
        }
    }

    #[test]
    fn track_loop_deficit_ignores_real_tracks_at_the_front() {
        // If a real track reached the front (loop just enabled, or queue edited),
        // replenishing must not push copies ahead of it.
        let queue = VecDeque::from(vec![
            sample_track("real-next").into(),
            loop_copy(&sample_track("copy")),
        ]);
        assert_eq!(
            track_loop_deficit(&queue, TRACK_LOOP_BUFFER),
            TRACK_LOOP_BUFFER
        );
    }
}
