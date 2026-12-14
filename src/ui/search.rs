//! Select menu for `/search` results.
//!
//! Option values carry the result index plus a re-resolvable target (the
//! track URI, or an `author - title` search term), so the interaction handler
//! needs no server-side state.

use lavalink_rs::model::track::TrackData;
use serenity::all::{
    CreateActionRow, CreateSelectMenu, CreateSelectMenuKind, CreateSelectMenuOption,
};

use crate::error::BotError;

/// Maximum results offered in one menu (Discord's option cap is 25).
pub const MAX_RESULTS: usize = 5;
/// Discord's limit for option labels, descriptions and values.
pub const MAX_FIELD_CHARS: usize = 100;

/// Build the select custom ID for a guild.
pub fn search_custom_id(guild_id: u64) -> String {
    format!("discordbot:search:{guild_id}")
}

/// Parse a select custom ID strictly.
pub fn parse_search_custom_id(raw: &str) -> Result<u64, BotError> {
    let invalid = || BotError::InvalidComponent("malformed custom ID".to_owned());
    let mut parts = raw.split(':');
    match (parts.next(), parts.next(), parts.next(), parts.next()) {
        (Some("discordbot" | "wavemelo"), Some("search"), Some(guild), None) => {
            if guild.is_empty()
                || guild.len() > 20
                || !guild.bytes().all(|byte| byte.is_ascii_digit())
                || (guild.len() > 1 && guild.starts_with('0'))
            {
                return Err(invalid());
            }
            guild.parse::<u64>().map_err(|_| invalid())
        }
        _ => Err(invalid()),
    }
}

/// Truncate to Discord's field limit without splitting Unicode.
pub fn clamp(value: &str) -> String {
    value.chars().take(MAX_FIELD_CHARS).collect()
}

/// Re-resolvable target for a track: its URI or an `author - title` search.
fn target(track: &TrackData) -> String {
    track
        .info
        .uri
        .clone()
        .filter(|uri| !uri.trim().is_empty())
        .unwrap_or_else(|| format!("{} - {}", track.info.author, track.info.title))
}

/// Build one option value: `<index>|<target>`, always within 100 characters.
pub fn option_value(index: usize, track: &TrackData) -> String {
    let prefix = format!("{index}|");
    let budget = MAX_FIELD_CHARS.saturating_sub(prefix.chars().count());
    let mut target = target(track);
    if target.chars().count() > budget {
        // A truncated URL is useless: fall back to a search term instead.
        target = format!("{} - {}", track.info.author, track.info.title);
    }
    let target: String = target.chars().take(budget).collect();
    format!("{prefix}{target}")
}

/// Parse an option value back into its index and target.
pub fn parse_option_value(value: &str) -> Option<(usize, String)> {
    let (index, target) = value.split_once('|')?;
    let index = index.parse::<usize>().ok()?;
    let target = target.trim();
    (!target.is_empty()).then(|| (index, target.to_owned()))
}

/// Render the result select menu.
pub fn search_rows(guild_id: u64, tracks: &[TrackData]) -> Vec<CreateActionRow> {
    let options = tracks
        .iter()
        .take(MAX_RESULTS)
        .enumerate()
        .map(|(index, track)| {
            CreateSelectMenuOption::new(
                clamp(&format!("{} · {}", track.info.author, track.info.title)),
                option_value(index, track),
            )
            .description(clamp(&track.info.title))
        })
        .collect::<Vec<_>>();
    vec![CreateActionRow::SelectMenu(
        CreateSelectMenu::new(
            search_custom_id(guild_id),
            CreateSelectMenuKind::String { options },
        )
        .placeholder("Elige una pista para reproducir"),
    )]
}

#[cfg(test)]
mod tests {
    use super::{clamp, option_value, parse_option_value, parse_search_custom_id, MAX_FIELD_CHARS};
    use lavalink_rs::model::track::TrackData;

    fn track(uri: Option<&str>) -> TrackData {
        let mut track = TrackData {
            encoded: "encoded".to_owned(),
            ..TrackData::default()
        };
        track.info.title = "A ".repeat(80);
        track.info.author = "Artist".to_owned();
        track.info.uri = uri.map(str::to_owned);
        track
    }

    #[test]
    fn parses_canonical_custom_ids() {
        assert_eq!(parse_search_custom_id("discordbot:search:42").unwrap(), 42);
        // Legacy prefix from buttons published before the rename.
        assert_eq!(parse_search_custom_id("wavemelo:search:42").unwrap(), 42);
        for invalid in [
            "discordbot:search:01",
            "discordbot:search:",
            "discordbot:search:1x",
            "discordbot:search:1:2",
            "discordbot:ctrl:1",
            "wavemelo:ctrl:1",
            "discordbot:search:123456789012345678901",
        ] {
            assert!(parse_search_custom_id(invalid).is_err(), "{invalid}");
        }
    }

    #[test]
    fn option_values_round_trip_within_limits() {
        let short = track(Some("https://example.com/watch?v=abc"));
        let value = option_value(2, &short);
        assert_eq!(value, "2|https://example.com/watch?v=abc");
        assert_eq!(
            parse_option_value(&value).unwrap(),
            (2, "https://example.com/watch?v=abc".to_owned())
        );

        // Overlong URIs are replaced by a search term, never truncated URLs.
        let long = track(Some(&format!("https://example.com/{}", "x".repeat(200))));
        let value = option_value(0, &long);
        assert!(value.chars().count() <= MAX_FIELD_CHARS);
        let (index, target) = parse_option_value(&value).unwrap();
        assert_eq!(index, 0);
        assert!(!target.starts_with("https://"));
        assert!(target.starts_with("Artist - A "));
    }

    #[test]
    fn empty_uris_fall_back_to_a_search_term() {
        let value = option_value(0, &track(Some("  ")));
        assert!(value.starts_with("0|Artist - "));
        assert!(parse_option_value(&value).is_some());
    }

    #[test]
    fn rejects_malformed_option_values() {
        for invalid in ["", "1", "x|target", "1|", "1|   "] {
            assert!(parse_option_value(invalid).is_none(), "{invalid}");
        }
        assert_eq!(clamp("abc").chars().count(), 3);
    }
}
