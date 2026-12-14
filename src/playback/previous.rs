//! Back navigation over the bounded started-track history.
//!
//! `GuildState::recent_identifiers` stores one Lavalink identifier per
//! started track, newest last, so the entry before the current one is the
//! previous track. Internal loop copies repeat the identifier they replay,
//! which makes them indistinguishable from the track itself and therefore
//! safe to collapse while walking back.

use std::collections::VecDeque;

use crate::audio::autoplay::video_id;
use crate::audio::query::{classify, Query};

/// Return the identifier of the track started before the current one.
///
/// Trailing entries equal to `current` are the current track and its internal
/// loop copies; they are skipped. Without a current track the newest entry is
/// the target. History is left untouched so a failed reload loses nothing.
pub fn previous_identifier(recent: &VecDeque<String>, current: Option<&str>) -> Option<String> {
    let mut end = recent.len();
    if let Some(current) = current {
        while end > 0 && recent[end - 1] == current {
            end -= 1;
        }
    }
    recent.get(end.checked_sub(1)?).cloned()
}

/// Remove the consumed previous entry and everything started after it.
///
/// Adjacent duplicates of the same track are loop copies, so they go too.
/// Returns false when the entry is not in history, leaving it intact.
pub fn forget_previous(recent: &mut VecDeque<String>, previous: &str) -> bool {
    let Some(position) = recent.iter().rposition(|entry| entry == previous) else {
        return false;
    };
    recent.truncate(position);
    while recent.back().is_some_and(|entry| entry == previous) {
        recent.pop_back();
    }
    true
}

/// Build the Lavalink query that resolves a remembered identifier.
///
/// YouTube identifiers replay exactly as a watch URL; everything else keeps
/// the generic classifier (URLs pass through, plain text becomes a search).
pub fn previous_query(identifier: &str) -> Option<Query> {
    match video_id(identifier) {
        Some(id) => Some(Query::Url(format!("https://www.youtube.com/watch?v={id}"))),
        None => classify(identifier).ok(),
    }
}

#[cfg(test)]
mod tests {
    use super::{forget_previous, previous_identifier, previous_query};
    use crate::audio::query::Query;
    use std::collections::VecDeque;

    fn history(entries: &[&str]) -> VecDeque<String> {
        entries.iter().map(|entry| (*entry).to_owned()).collect()
    }

    #[test]
    fn previous_identifier_needs_an_earlier_entry() {
        assert_eq!(previous_identifier(&VecDeque::new(), Some("a")), None);
        assert_eq!(previous_identifier(&history(&["a"]), Some("a")), None);
        assert_eq!(
            previous_identifier(&history(&["a"]), None),
            Some("a".to_owned())
        );
    }

    #[test]
    fn previous_identifier_skips_the_current_track() {
        let recent = history(&["a", "b", "c"]);
        assert_eq!(
            previous_identifier(&recent, Some("c")),
            Some("b".to_owned())
        );
        // Without the current filter the newest entry would win.
        assert_eq!(previous_identifier(&recent, None), Some("c".to_owned()));
    }

    #[test]
    fn previous_identifier_collapses_loop_copies() {
        let recent = history(&["a", "b", "b", "b"]);
        assert_eq!(
            previous_identifier(&recent, Some("b")),
            Some("a".to_owned())
        );
    }

    #[test]
    fn forgetting_previous_drops_the_tail() {
        let mut recent = history(&["a", "b", "c"]);
        assert!(forget_previous(&mut recent, "b"));
        assert_eq!(recent, history(&["a"]));
    }

    #[test]
    fn forgetting_previous_keeps_unknown_entries() {
        let mut recent = history(&["a"]);
        assert!(!forget_previous(&mut recent, "missing"));
        assert_eq!(recent, history(&["a"]));
    }

    #[test]
    fn repeated_navigation_walks_further_back() {
        let mut recent = history(&["a", "b", "c"]);
        for expected in ["b", "a"] {
            let current = recent.back().map(String::as_str);
            let previous = previous_identifier(&recent, current).unwrap();
            assert_eq!(previous, expected);
            assert!(forget_previous(&mut recent, &previous));
            // The replayed track starts and enters history again.
            recent.push_back(previous);
        }
        assert_eq!(previous_identifier(&recent, Some("a")), None);
    }

    #[test]
    fn previous_query_prefers_exact_youtube_urls() {
        assert_eq!(
            previous_query("dQw4w9WgXcQ").unwrap(),
            Query::Url("https://www.youtube.com/watch?v=dQw4w9WgXcQ".to_owned())
        );
    }

    #[test]
    fn previous_query_keeps_other_identifiers_usable() {
        assert_eq!(
            previous_query("https://soundcloud.com/artist/track").unwrap(),
            Query::Url("https://soundcloud.com/artist/track".to_owned())
        );
        assert_eq!(
            previous_query("98765").unwrap(),
            Query::Search("ytsearch:98765".to_owned())
        );
        assert_eq!(previous_query(""), None);
    }
}
