//! Lyrics retrieval from the keyless LRCLIB service.
//!
//! The client is built once at startup with a shared connection pool and a
//! short timeout so a sluggish upstream never blocks a slash-command reply.
//! YouTube-sourced titles and channel names are cleaned before lookup, and a
//! search fallback covers uploads whose metadata never matches an exact
//! LRCLIB record. Parsing and chunking are pure functions so they stay fully
//! deterministic and easy to test.

use std::time::Duration;

use reqwest::StatusCode;
use serde_json::Value;

/// User-Agent advertised to LRCLIB (the service asks clients to identify
/// themselves; this value contains no user or host information).
pub const USER_AGENT: &str = concat!("discordbot/", env!("CARGO_PKG_VERSION"));

/// Base URL for the LRCLIB get-by-name endpoint.
pub const LRCLIB_GET_URL: &str = "https://lrclib.net/api/get";

/// Base URL for the LRCLIB fuzzy search endpoint.
pub const LRCLIB_SEARCH_URL: &str = "https://lrclib.net/api/search";

/// HTTP timeout applied to every lyrics request.
pub const LYRICS_TIMEOUT: Duration = Duration::from_secs(8);

/// Bracketed suffixes that YouTube uploaders append to video titles but that
/// are never part of the canonical song title.
const YOUTUBE_TITLE_NOISE_TAGS: &[&str] = &[
    "official video",
    "official music video",
    "official audio",
    "official lyric video",
    "official lyrics video",
    "official visualizer",
    "official visualiser",
    "official video hd",
    "official hd video",
    "official audio only",
    "official audio stream",
    "official hd",
    "official",
    "lyric video",
    "lyrics video",
    "lyric video hd",
    "music video",
    "video",
    "audio",
    "audio only",
    "visualizer",
    "visualiser",
    "with lyrics",
    "lyrics on screen",
    "on screen lyrics",
    "color coded lyrics",
    "colour coded lyrics",
    "lyrics",
    "lyric",
    "m v",
    "mv",
    "hd",
    "hq",
    "4k",
    "8k",
    "1080p",
    "720p",
    "explicit",
    "clean",
    "clean version",
    "explicit version",
    "stream",
    "out now",
    "eng sub",
    "english subs",
    "subtitles",
];

/// Maximum characters per embed description.
///
/// Discord's hard limit is 4096 characters; we leave headroom for the title
/// and any footer we may attach.
pub const EMBED_DESCRIPTION_LIMIT: usize = 3900;

/// Maximum embeds that fit in a single Discord message.
pub const MAX_EMBEDS_PER_MESSAGE: usize = 10;

/// A parsed LRCLIB response ready for display.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LyricsRecord {
    pub track_name: String,
    pub artist_name: String,
    pub album_name: String,
    pub plain_lyrics: String,
    /// Raw LRC text with timestamps, when LRCLIB provides it.
    pub synced_lyrics: Option<String>,
    pub instrumental: bool,
}

/// Outcome of a single LRCLIB lookup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LyricsOutcome {
    /// Lyrics were found and parsed.
    Found(LyricsRecord),
    /// LRCLIB returned 404 for the requested track.
    NotFound,
    /// LRCLIB returned 429; the caller should back off.
    RateLimited,
}

/// Reusable reqwest client configured for LRCLIB access.
#[derive(Clone, Debug)]
pub struct LyricsClient {
    http: reqwest::Client,
}

impl LyricsClient {
    /// Build a new client. Fails only if the TLS backend cannot be
    /// initialized, which on supported platforms is a configuration error.
    pub fn new() -> Result<Self, reqwest::Error> {
        let http = reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .timeout(LYRICS_TIMEOUT)
            .build()?;
        Ok(Self { http })
    }

    /// Look up lyrics by track name and optional artist.
    ///
    /// YouTube-sourced metadata is cleaned first. The exact `track_name` plus
    /// cleaned `artist_name` query is attempted; if LRCLIB answers `404` the
    /// search endpoint is tried with the cleaned title only, so titles in the
    /// form `Artist - Title` still resolve. An empty artist is permitted.
    pub async fn fetch(
        &self,
        track: &str,
        artist: &str,
    ) -> Result<LyricsOutcome, crate::error::BotError> {
        let query = LyricsQuery::new(track, artist)?;

        let mut request = self
            .http
            .get(LRCLIB_GET_URL)
            .query(&[("track_name", query.track.as_str())]);
        if !query.artist.is_empty() {
            request = request.query(&[("artist_name", query.artist.as_str())]);
        }

        let response = request
            .send()
            .await
            .map_err(|error| crate::error::BotError::Lyrics(error_message(&error)))?;

        match response.status() {
            StatusCode::OK => {
                let body: Value = response
                    .json()
                    .await
                    .map_err(|error| crate::error::BotError::Lyrics(error_message(&error)))?;
                parse_record(&body)
                    .map(LyricsOutcome::Found)
                    .ok_or_else(|| {
                        crate::error::BotError::Lyrics("invalid lyrics response".to_owned())
                    })
            }
            StatusCode::NOT_FOUND => self.search_fallback(&query).await,
            StatusCode::TOO_MANY_REQUESTS => Ok(LyricsOutcome::RateLimited),
            _ => {
                // Non-2xx that is not a known graceful case.
                Err(crate::error::BotError::Lyrics(format!(
                    "lyrics service returned status {}",
                    response.status().as_u16()
                )))
            }
        }
    }

    /// Search LRCLIB using only the cleaned title.
    ///
    /// The first search hit with usable lyrics is returned. Hits are ordered
    /// by LRCLIB's own relevance ranking, which matches `Artist - Title`
    /// YouTube uploads against their canonical records.
    async fn search_fallback(
        &self,
        query: &LyricsQuery,
    ) -> Result<LyricsOutcome, crate::error::BotError> {
        let response = self
            .http
            .get(LRCLIB_SEARCH_URL)
            .query(&[("q", query.search.as_str())])
            .send()
            .await
            .map_err(|error| crate::error::BotError::Lyrics(error_message(&error)))?;

        match response.status() {
            StatusCode::OK => {
                let body: Value = response
                    .json()
                    .await
                    .map_err(|error| crate::error::BotError::Lyrics(error_message(&error)))?;
                Ok(select_search_result(&body)
                    .map_or(LyricsOutcome::NotFound, LyricsOutcome::Found))
            }
            StatusCode::NOT_FOUND => Ok(LyricsOutcome::NotFound),
            StatusCode::TOO_MANY_REQUESTS => Ok(LyricsOutcome::RateLimited),
            status => Err(crate::error::BotError::Lyrics(format!(
                "lyrics service returned status {}",
                status.as_u16()
            ))),
        }
    }
}

/// Cleaned parameters for one lyrics lookup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LyricsQuery {
    /// Cleaned track name, used for the exact `get` request.
    pub track: String,
    /// Cleaned artist name; empty when no artist was supplied.
    pub artist: String,
    /// Cleaned title, used as the `q` parameter for the search fallback.
    pub search: String,
}

impl LyricsQuery {
    /// Validate and clean a raw track/artist pair.
    ///
    /// Fails with `InvalidQuery` when the track title is empty after cleaning,
    /// which can happen for input consisting only of noise tags.
    pub fn new(track: &str, artist: &str) -> Result<Self, crate::error::BotError> {
        let cleaned = clean_youtube_metadata(track, artist);
        if cleaned.track.is_empty() {
            return Err(crate::error::BotError::InvalidQuery(
                "lyrics query must include a track name".to_owned(),
            ));
        }
        Ok(cleaned)
    }
}

/// Strip YouTube-only noise from a track title and channel name.
///
/// Artist suffixes such as `VEVO` and ` - Topic` are removed, as are bracketed
/// decorations like `(Visualizer)`, `(Official Video)`, or `[Lyrics]`. Input
/// that contains none of these is returned unchanged apart from trimming and
/// whitespace normalization, so ordinary titles keep working.
pub fn clean_youtube_metadata(track: &str, artist: &str) -> LyricsQuery {
    let mut cleaned_artist = clean_youtube_artist(artist);
    let mut cleaned_track = clean_youtube_title(track);

    // YouTube titles frequently repeat the channel: "Artist - Title".
    // When that happens, take the part after the dash as the title.
    if let Some((prefix, rest)) = cleaned_track.split_once(" - ") {
        let prefix = normalize_whitespace(prefix);
        if !prefix.is_empty() && !rest.trim().is_empty() {
            let prefix_matches_artist =
                !cleaned_artist.is_empty() && same_name(&prefix, &cleaned_artist);
            // The channel name is often a squashed form such as
            // "SteveLacyVEVO", so match on normalized characters and prefer
            // the spaced form from the title when they agree.
            if prefix_matches_artist {
                cleaned_track = normalize_whitespace(rest);
                cleaned_artist = prefix;
            }
        }
    }

    LyricsQuery {
        search: cleaned_track.clone(),
        track: cleaned_track,
        artist: cleaned_artist,
    }
}

/// Compare two names ignoring case, spacing, and punctuation.
fn same_name(left: &str, right: &str) -> bool {
    let normalize = |text: &str| -> String {
        text.chars()
            .filter(|ch| ch.is_alphanumeric())
            .flat_map(char::to_lowercase)
            .collect()
    };
    normalize(left) == normalize(right)
}

/// Remove bracketed upload decorations from a video title.
pub fn clean_youtube_title(title: &str) -> String {
    let mut text = title.to_owned();

    // Repeatedly drop trailing bracketed groups that are pure noise, so
    // "Title (Official Video) [Lyrics]" collapses fully.
    while let Some((head, group)) = split_trailing_bracket(&text) {
        if !is_noise_group(group) {
            break;
        }
        text = head.to_owned();
    }

    normalize_whitespace(&text)
}

/// Strip VEVO and ` - Topic` suffixes from a YouTube channel name.
pub fn clean_youtube_artist(artist: &str) -> String {
    let trimmed = artist.trim();
    if trimmed.is_empty() {
        return String::new();
    }

    let mut name = trimmed;

    // Auto-generated topic channels are named "Artist - Topic".
    if let Some(stripped) = strip_suffix_ignore_case(name, " - Topic") {
        if !stripped.trim().is_empty() {
            name = stripped;
        }
    }

    let name = strip_suffix_ignore_case(name, "VEVO").unwrap_or(name);

    // Only strip VEVO when it leaves a real name, so a channel literally named
    // "VEVO" survives.
    let candidate = normalize_whitespace(name);
    if candidate.is_empty() {
        normalize_whitespace(trimmed)
    } else {
        candidate
    }
}

/// Return `Some(prefix)` when `text` ends with `suffix`, ignoring ASCII case.
fn strip_suffix_ignore_case<'a>(text: &'a str, suffix: &str) -> Option<&'a str> {
    let start = text.len().checked_sub(suffix.len())?;
    if !text.is_char_boundary(start) {
        return None;
    }
    if text[start..].eq_ignore_ascii_case(suffix) {
        Some(&text[..start])
    } else {
        None
    }
}

/// Split `"Title (Tag)"` into `("Title", "Tag")`.
///
/// Returns `None` unless the text ends with a closing bracket that has a
/// matching opening bracket.
fn split_trailing_bracket(text: &str) -> Option<(&str, &str)> {
    let trimmed = text.trim_end();
    let mut chars = trimmed.char_indices().rev();
    let (close_index, closer) = chars.next()?;
    let opener = match closer {
        ')' => '(',
        ']' => '[',
        '}' => '{',
        _ => return None,
    };

    let mut depth = 0_u32;
    for (index, ch) in trimmed.char_indices().rev() {
        if ch == closer {
            depth += 1;
        } else if ch == opener {
            depth -= 1;
            if depth == 0 {
                let head = trimmed[..index].trim_end();
                let group = trimmed[index + opener.len_utf8()..close_index].trim();
                return Some((head, group));
            }
        }
    }
    None
}

/// Decide whether the contents of a bracketed group are upload noise.
fn is_noise_group(group: &str) -> bool {
    let normalized = group
        .to_ascii_lowercase()
        .replace(['-', '_', '/'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");

    YOUTUBE_TITLE_NOISE_TAGS
        .iter()
        .any(|noise| *noise == normalized)
}

/// Collapse runs of whitespace into single spaces and trim the ends.
pub fn normalize_whitespace(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Pick the best usable record from an LRCLIB search response.
///
/// LRCLIB orders results by its own relevance ranking, so the first entry with
/// displayable content wins. Entries that parse but carry neither lyrics nor an
/// instrumental flag are skipped rather than shown as an empty embed.
pub fn select_search_result(value: &Value) -> Option<LyricsRecord> {
    value.as_array()?.iter().find_map(|entry| {
        parse_record(entry).filter(|record| {
            record.instrumental
                || !record.plain_lyrics.trim().is_empty()
                || record.synced_lyrics.is_some()
        })
    })
}

/// Build a stable user-facing error string from a reqwest failure.
fn error_message(error: &reqwest::Error) -> String {
    if error.is_timeout() {
        "lyrics request timed out".to_owned()
    } else if error.is_connect() {
        "could not reach the lyrics service".to_owned()
    } else if error.is_decode() {
        "lyrics response could not be decoded".to_owned()
    } else {
        "lyrics request failed".to_owned()
    }
}

/// Pure JSON parser for the LRCLIB `get` response shape.
///
/// Returns `None` if the essential fields (`trackName`, `plainLyrics` or
/// `syncedLyrics`) are missing or the wrong type. Instrumental tracks are
/// accepted but flagged so the command can display a short notice.
pub fn parse_record(value: &Value) -> Option<LyricsRecord> {
    let track_name = value.get("trackName")?.as_str()?.to_owned();
    let artist_name = value
        .get("artistName")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    let album_name = value
        .get("albumName")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    let instrumental = value
        .get("instrumental")
        .and_then(Value::as_bool)
        .unwrap_or(false);

    let plain = value
        .get("plainLyrics")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned);
    let synced = value
        .get("syncedLyrics")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned);

    let lyrics = match (plain, synced.clone()) {
        (Some(text), _) if !text.trim().is_empty() => text,
        (_, Some(text)) if !text.trim().is_empty() => strip_sync_timestamps(&text),
        _ => {
            if instrumental {
                String::new()
            } else {
                return None;
            }
        }
    };

    Some(LyricsRecord {
        track_name,
        artist_name,
        album_name,
        plain_lyrics: lyrics,
        synced_lyrics: synced.filter(|text| !text.trim().is_empty()),
        instrumental,
    })
}

/// Remove `[MM:SS.xx]` or `[MM:SS]` prefixes from every line of synced
/// lyrics, keeping the original language intact.
pub fn strip_sync_timestamps(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    for line in text.split('\n') {
        let trimmed = line.trim_start();
        let rest = strip_sync_prefix(trimmed);
        if !output.is_empty() {
            output.push('\n');
        }
        output.push_str(rest);
    }
    output
}

fn strip_sync_prefix(line: &str) -> &str {
    let bytes = line.as_bytes();
    if bytes.first() != Some(&b'[') {
        return line;
    }
    let Some(close) = bytes.iter().position(|b| *b == b']') else {
        return line;
    };
    // Only treat it as a timestamp if the bracketed content looks like
    // digits, colons and dots; keep things like "[Chorus]" intact.
    let inner = &bytes[1..close];
    if inner.is_empty()
        || !inner
            .iter()
            .all(|b| b.is_ascii_digit() || *b == b':' || *b == b'.')
    {
        return line;
    }
    let rest = &line[close + 1..];
    rest.trim_start()
}

/// Split lyrics into chunks that fit inside the embed description limit,
/// breaking on line boundaries whenever possible.
pub fn chunk_lyrics(text: &str, limit: usize) -> Vec<String> {
    let limit = limit.max(1);
    if text.is_empty() {
        return Vec::new();
    }

    let mut chunks = Vec::new();
    let mut current = String::new();

    for line in text.split('\n') {
        let addition = if current.is_empty() {
            line.to_owned()
        } else {
            format!("\n{line}")
        };

        if current.len() + addition.len() <= limit {
            current.push_str(&addition);
            continue;
        }

        if !current.is_empty() {
            chunks.push(std::mem::take(&mut current));
        }

        if line.len() <= limit {
            current = line.to_owned();
            continue;
        }

        // Long line: split on character boundaries.
        for piece in split_long_line(line, limit) {
            chunks.push(piece);
        }
    }

    if !current.is_empty() {
        chunks.push(current);
    }
    chunks
}

fn split_long_line(line: &str, limit: usize) -> Vec<String> {
    let mut pieces = Vec::new();
    let mut start = 0;
    while start < line.len() {
        let end = (start + limit).min(line.len());
        // Walk back to the nearest char boundary.
        let mut boundary = end;
        while boundary > start && !line.is_char_boundary(boundary) {
            boundary -= 1;
        }
        if boundary == start {
            // Single character is larger than the limit; force it through.
            let next = line[start..]
                .chars()
                .next()
                .map(|c| c.len_utf8())
                .unwrap_or(1);
            pieces.push(line[start..start + next].to_owned());
            start += next;
        } else {
            pieces.push(line[start..boundary].to_owned());
            start = boundary;
        }
    }
    pieces
}

/// Parse a user-supplied `/lyrics` argument into `(track, artist)`.
///
/// A leading `"artist - title"` separator is recognized; otherwise the whole
/// input is treated as the track name.
pub fn parse_query(input: &str) -> (String, String) {
    let trimmed = input.trim();
    if let Some((left, right)) = trimmed.split_once(" - ") {
        let artist = left.trim();
        let title = right.trim();
        if !artist.is_empty() && !title.is_empty() {
            return (title.to_owned(), artist.to_owned());
        }
    }
    (trimmed.to_owned(), String::new())
}

/// One timestamped line of synced lyrics.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LyricLine {
    pub at_ms: u64,
    pub text: String,
}

/// Parse LRC text into sorted, non-empty lines.
///
/// Lines may carry several timestamps (`[00:12.00][00:40.00]chorus`); metadata
/// tags such as `[ar:artist]` are ignored because their content is not numeric.
pub fn parse_lrc(text: &str) -> Vec<LyricLine> {
    let mut lines = Vec::new();
    for raw in text.lines() {
        let mut rest = raw.trim_start();
        let mut stamps = Vec::new();
        while let Some(after) = rest.strip_prefix('[') {
            let Some(close) = after.find(']') else { break };
            let (inner, tail) = after.split_at(close);
            let Some(at_ms) = parse_timestamp(inner) else {
                break;
            };
            stamps.push(at_ms);
            rest = &tail[1..];
        }
        let lyric = rest.trim();
        if lyric.is_empty() {
            continue;
        }
        for at_ms in stamps {
            lines.push(LyricLine {
                at_ms,
                text: lyric.to_owned(),
            });
        }
    }
    lines.sort_by_key(|line| line.at_ms);
    lines
}

/// Parse `mm:ss.xx` or `mm:ss` into milliseconds.
fn parse_timestamp(inner: &str) -> Option<u64> {
    let (minutes, rest) = inner.split_once(':')?;
    let (seconds, fraction) = match rest.split_once('.') {
        Some((seconds, fraction)) => (seconds, Some(fraction)),
        None => (rest, None),
    };
    let minutes = minutes.parse::<u64>().ok()?;
    let seconds = seconds.parse::<u64>().ok()?;
    if seconds >= 60 {
        return None;
    }
    let millis = match fraction {
        None => 0,
        Some(fraction) => {
            if fraction.is_empty() || fraction.len() > 3 {
                return None;
            }
            let value = fraction.parse::<u64>().ok()?;
            value * 10u64.pow(3 - fraction.len() as u32)
        }
    };
    let millis = minutes
        .checked_mul(60_000)?
        .checked_add(seconds.checked_mul(1000)?)?
        .checked_add(millis)?;
    Some(millis)
}

/// Index of the line active at `position_ms`, if any.
pub fn line_index(lines: &[LyricLine], position_ms: u64) -> Option<usize> {
    let found = lines.partition_point(|line| line.at_ms <= position_ms);
    found.checked_sub(1)
}

/// Render a window of lines around `index`, marking the active one.
pub fn window(lines: &[LyricLine], index: usize, before: usize, after: usize) -> String {
    let start = index.saturating_sub(before);
    let end = (index + after + 1).min(lines.len());
    lines[start..end]
        .iter()
        .enumerate()
        .map(|(offset, line)| {
            if start + offset == index {
                format!("▶ {}", line.text)
            } else {
                format!("   {}", line.text)
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample_record() -> Value {
        json!({
            "id": 1,
            "trackName": "Bohemian Rhapsody",
            "artistName": "Queen",
            "albumName": "A Night at the Opera",
            "duration": 355,
            "instrumental": false,
            "plainLyrics": "Is this the real life?\nIs this just fantasy?",
            "syncedLyrics": "[00:00.15] Is this the real life?\n[00:07.13] Is this just fantasy?"
        })
    }

    #[test]
    fn parses_lrc_lines() {
        let lines = parse_lrc(
            "[ar:Queen]\n[00:00.15] Is this the real life?\n[00:07.13]Is this just fantasy?\n[01:02] no fraction\n[00:12.00][00:40.50] chorus\n\n",
        );
        assert_eq!(lines.len(), 5);
        assert_eq!(lines[0].at_ms, 150);
        assert_eq!(lines[0].text, "Is this the real life?");
        assert_eq!(lines[1].at_ms, 7_130);
        assert_eq!(lines[1].text, "Is this just fantasy?");
        assert_eq!(lines[2].at_ms, 12_000);
        assert_eq!(lines[3].at_ms, 40_500);
        assert_eq!(lines[4].at_ms, 62_000);
        assert!(lines.windows(2).all(|pair| pair[0].at_ms <= pair[1].at_ms));
        assert!(parse_lrc("[00:99.00] bad seconds").is_empty());
        assert!(parse_lrc("[00:01.abc] bad fraction").is_empty());
        // Huge minutes overflow: rejected instead of panicking.
        assert!(parse_lrc("[18446744073709551615:00.00] huge").is_empty());
        // Fractions of one and three digits scale to milliseconds.
        let scaled = parse_lrc("[00:01.5] half\n[00:01.500] full");
        assert_eq!(scaled[0].at_ms, 1_500);
        assert_eq!(scaled[1].at_ms, 1_500);
    }

    #[test]
    fn selects_and_renders_the_active_line() {
        let lines = parse_lrc("[00:00.00] one\n[00:05.00] two\n[00:10.00] three");
        assert_eq!(line_index(&lines, 0), Some(0));
        assert_eq!(line_index(&lines, 4_999), Some(0));
        assert_eq!(line_index(&lines, 5_000), Some(1));
        assert_eq!(line_index(&lines, 60_000), Some(2));
        assert_eq!(line_index(&[], 1_000), None);

        let rendered = window(&lines, 1, 1, 1);
        assert_eq!(rendered, "   one\n▶ two\n   three");
        let edge = window(&lines, 0, 2, 1);
        assert_eq!(edge, "▶ one\n   two");
    }

    #[test]
    fn parse_record_extracts_canonical_fields() {
        let record = parse_record(&sample_record()).unwrap();
        assert_eq!(record.track_name, "Bohemian Rhapsody");
        assert_eq!(record.artist_name, "Queen");
        assert_eq!(record.album_name, "A Night at the Opera");
        assert!(!record.instrumental);
        assert!(record.plain_lyrics.contains("real life"));
        assert!(record
            .synced_lyrics
            .as_deref()
            .is_some_and(|synced| synced.contains("[00:07.13]")));
    }

    #[test]
    fn parse_record_falls_back_to_synced_lyrics() {
        let value = json!({
            "trackName": "T",
            "artistName": "A",
            "syncedLyrics": "[00:00.00] hello\n[00:05.00] world"
        });
        let record = parse_record(&value).unwrap();
        assert_eq!(record.plain_lyrics, "hello\nworld");
    }

    #[test]
    fn parse_record_accepts_instrumental_with_empty_lyrics() {
        let value = json!({
            "trackName": "Interlude",
            "artistName": "A",
            "instrumental": true,
            "plainLyrics": ""
        });
        let record = parse_record(&value).unwrap();
        assert!(record.instrumental);
        assert!(record.plain_lyrics.is_empty());
    }

    #[test]
    fn parse_record_rejects_responses_without_text() {
        let value = json!({
            "trackName": "T",
            "artistName": "A"
        });
        assert!(parse_record(&value).is_none());
    }

    #[test]
    fn strip_sync_timestamps_preserves_language_and_labels() {
        let input = "[00:00.15] ボヘミアン\n[Chorus] la la\n[01:02.30] end";
        assert_eq!(
            strip_sync_timestamps(input),
            "ボヘミアン\n[Chorus] la la\nend"
        );
    }

    #[test]
    fn chunk_lyrics_fits_within_limit_and_respects_lines() {
        let text = "aaa\nbbb\nccc\nddd";
        let chunks = chunk_lyrics(text, 7);
        for chunk in &chunks {
            assert!(chunk.len() <= 7);
        }
        assert_eq!(chunks.join("\n"), text);
    }

    #[test]
    fn chunk_lyrics_splits_long_lines_safely() {
        let long = "a".repeat(50);
        let chunks = chunk_lyrics(&long, 20);
        assert!(chunks.len() >= 3);
        for chunk in &chunks {
            assert!(chunk.len() <= 20);
        }
        assert_eq!(chunks.join(""), long);
    }

    #[test]
    fn chunk_lyrics_handles_unicode_boundaries() {
        // Each Japanese hiragana is 3 UTF-8 bytes; limit of 7 bytes must
        // never slice a character in half.
        let text = "あいうえおかきくけこ";
        let chunks = chunk_lyrics(text, 7);
        for chunk in &chunks {
            assert!(chunk.len() <= 7);
            assert!(chunk.chars().count() <= 2);
        }
        assert_eq!(chunks.join(""), text);
    }

    #[test]
    fn chunk_lyrics_returns_empty_for_empty_input() {
        assert!(chunk_lyrics("", 100).is_empty());
    }

    #[test]
    fn parse_query_splits_artist_and_title() {
        assert_eq!(
            parse_query("Queen - Bohemian Rhapsody"),
            ("Bohemian Rhapsody".to_owned(), "Queen".to_owned())
        );
        assert_eq!(
            parse_query("  Artist  -  Title  "),
            ("Title".to_owned(), "Artist".to_owned())
        );
    }

    #[test]
    fn parse_query_falls_back_to_plain_track() {
        assert_eq!(
            parse_query("Bohemian Rhapsody"),
            ("Bohemian Rhapsody".to_owned(), String::new())
        );
        assert_eq!(
            parse_query(" - orphan"),
            ("- orphan".to_owned(), String::new())
        );
    }

    #[test]
    fn clean_youtube_metadata_handles_steve_lacy_visualizer() {
        // Regression: live Discord test returned "SteveLacyVEVO" plus
        // "Steve Lacy - oh yeah? (Visualizer)", which 404'd on LRCLIB.
        let query = clean_youtube_metadata("Steve Lacy - oh yeah? (Visualizer)", "SteveLacyVEVO");
        assert_eq!(query.track, "oh yeah?");
        assert_eq!(query.artist, "Steve Lacy");
        assert_eq!(query.search, "oh yeah?");
    }

    #[test]
    fn clean_youtube_metadata_strips_topic_channels() {
        let query = clean_youtube_metadata("oh yeah?", "Steve Lacy - Topic");
        assert_eq!(query.track, "oh yeah?");
        assert_eq!(query.artist, "Steve Lacy");
    }

    #[test]
    fn clean_youtube_title_removes_common_decorations() {
        let cases = [
            ("Song (Official Video)", "Song"),
            ("Song (Official Audio)", "Song"),
            ("Song [Lyrics]", "Song"),
            ("Song (Lyric Video)", "Song"),
            ("Song (Visualizer)", "Song"),
            ("Song (Official Music Video) [HD]", "Song"),
            ("Song [Official Video] (4K)", "Song"),
            ("Song {Official Audio}", "Song"),
            ("Song (Lyrics on Screen)", "Song"),
            ("Song (OFFICIAL VIDEO)", "Song"),
        ];
        for (input, expected) in cases {
            assert_eq!(clean_youtube_title(input), expected, "input: {input}");
        }
    }

    #[test]
    fn clean_youtube_title_keeps_meaningful_parentheses() {
        assert_eq!(clean_youtube_title("Song (Live)"), "Song (Live)");
        assert_eq!(
            clean_youtube_title("Song (feat. Someone)"),
            "Song (feat. Someone)"
        );
        assert_eq!(
            clean_youtube_title("(I Can't Get No) Satisfaction"),
            "(I Can't Get No) Satisfaction"
        );
    }

    #[test]
    fn clean_youtube_metadata_keeps_hyphenated_titles_without_artist_match() {
        // A dash inside a real title must not be treated as an artist prefix.
        let query = clean_youtube_metadata("Love - hate relationship", "SomeBand");
        assert_eq!(query.track, "Love - hate relationship");
        assert_eq!(query.artist, "SomeBand");
    }

    #[test]
    fn clean_youtube_artist_removes_vevo_and_topic_only() {
        // The channel suffix is stripped even without spaces; the spaced form
        // is recovered from an "Artist - Title" title by
        // `clean_youtube_metadata`.
        assert_eq!(clean_youtube_artist("SteveLacyVEVO"), "SteveLacy");
        assert_eq!(clean_youtube_artist("Steve Lacy VEVO"), "Steve Lacy");
        assert_eq!(clean_youtube_artist("Steve Lacy - Topic"), "Steve Lacy");
        assert_eq!(clean_youtube_artist("  Queen  "), "Queen");
        assert_eq!(clean_youtube_artist(""), "");
        // A channel literally named VEVO must survive.
        assert_eq!(clean_youtube_artist("VEVO"), "VEVO");
    }

    #[test]
    fn clean_youtube_metadata_leaves_ordinary_queries_untouched() {
        let query = clean_youtube_metadata("Bohemian Rhapsody", "Queen");
        assert_eq!(query.track, "Bohemian Rhapsody");
        assert_eq!(query.artist, "Queen");
        assert_eq!(query.search, "Bohemian Rhapsody");
    }

    #[test]
    fn clean_youtube_metadata_normalizes_whitespace_and_unicode() {
        let query = clean_youtube_metadata("  夜に駆ける   (Official Video)  ", "  YOASOBI  ");
        assert_eq!(query.track, "夜に駆ける");
        assert_eq!(query.artist, "YOASOBI");
    }

    #[test]
    fn clean_youtube_metadata_rejects_noise_only_titles() {
        assert!(LyricsQuery::new("(Official Video)", "").is_err());
        assert!(LyricsQuery::new("   ", "").is_err());
    }

    #[test]
    fn select_search_result_skips_empty_entries_and_returns_first_hit() {
        let body = json!([
            { "trackName": "Empty", "artistName": "A", "plainLyrics": "" },
            { "trackName": "Video Upload", "artistName": "Steve Lacy",
              "plainLyrics": "Come on, come on, come on" },
            { "trackName": "Later", "artistName": "B", "plainLyrics": "other" }
        ]);
        let record = select_search_result(&body).unwrap();
        assert_eq!(record.track_name, "Video Upload");
    }

    #[test]
    fn select_search_result_handles_empty_and_malformed_bodies() {
        assert!(select_search_result(&json!([])).is_none());
        assert!(select_search_result(&json!({})).is_none());
        assert!(select_search_result(&json!("not an array")).is_none());
    }

    #[test]
    fn select_search_result_accepts_instrumental_records() {
        let body = json!([
            { "trackName": "Interlude", "artistName": "A", "instrumental": true, "plainLyrics": "" }
        ]);
        let record = select_search_result(&body).unwrap();
        assert!(record.instrumental);
    }

    #[test]
    fn embed_limit_leaves_headroom_for_discord_cap() {
        const { assert!(EMBED_DESCRIPTION_LIMIT <= 4096) };
        const { assert!(EMBED_DESCRIPTION_LIMIT >= 3000) };
    }
}
