//! Curated live radio stations.
//!
//! Every URL was loaded through Lavalink 4.2.2 (loadType `track`) on
//! 2026-12-06 before being added; the tests only assert the shape, because
//! the network is not available in unit tests. SomaFM streams were dropped:
//! they answer 403 to the Java/Lavalink user agent.

use std::sync::OnceLock;

/// One live radio station.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Station {
    /// Stable identifier used by the radio command.
    pub id: &'static str,
    /// Display name.
    pub name: &'static str,
    /// Short genre hint shown in the list.
    pub genre: &'static str,
    /// Direct stream URL (HTTPS, verified).
    pub url: &'static str,
}

/// Curated public radio stations (free, listener-supported streams).
pub const STATIONS: [Station; 8] = [
    Station {
        id: "paradise",
        name: "Radio Paradise",
        genre: "rock / world ecléctico",
        url: "https://stream.radioparadise.com/mp3-128",
    },
    Station {
        id: "mellow",
        name: "Radio Paradise Mellow",
        genre: "chill / acústico",
        url: "https://stream.radioparadise.com/mellow-128",
    },
    Station {
        id: "fip",
        name: "FIP",
        genre: "ecléctico francés",
        url: "https://icecast.radiofrance.fr/fip-midfi.mp3",
    },
    Station {
        id: "fipjazz",
        name: "FIP Jazz",
        genre: "jazz",
        url: "https://icecast.radiofrance.fr/fipjazz-midfi.mp3",
    },
    Station {
        id: "fipgroove",
        name: "FIP Groove",
        genre: "funk / groove",
        url: "https://icecast.radiofrance.fr/fipgroove-midfi.mp3",
    },
    Station {
        id: "swissjazz",
        name: "Radio Swiss Jazz",
        genre: "jazz",
        url: "https://stream.srg-ssr.ch/m/rsj/mp3_128",
    },
    Station {
        id: "swissclassic",
        name: "Radio Swiss Classic",
        genre: "clásica",
        url: "https://stream.srg-ssr.ch/m/rsc_de/mp3_128",
    },
    Station {
        id: "kexp",
        name: "KEXP",
        genre: "indie / alternativa",
        url: "https://kexp-mp3-128.streamguys1.com/kexp128.mp3",
    },
];

/// Parsed `DISCORD_BOT_RADIO_EXTRA` stations, initialized once per process.
static EXTRA_STATIONS: OnceLock<Vec<Station>> = OnceLock::new();

/// Extra stations configured through `DISCORD_BOT_RADIO_EXTRA`.
///
/// The variable holds `;`-separated entries with `|`-separated fields:
/// `id|name|genre|url`. Malformed or duplicate entries are skipped with a
/// warning. It is read once; later calls reuse the parsed list.
pub fn extras() -> &'static [Station] {
    EXTRA_STATIONS.get_or_init(|| {
        let raw = crate::settings::radio_extra();
        let base_ids: Vec<&str> = STATIONS.iter().map(|station| station.id).collect();
        parse_extra_entries(&raw, &base_ids)
            .into_iter()
            .map(|(id, name, genre, url)| Station {
                id: leak(id),
                name: leak(name),
                genre: leak(genre),
                url: leak(url),
            })
            .collect()
    })
}

/// Every station for an explicit extras list: the curated catalog followed
/// by the extras. Production passes the parsed extras, so tests never depend
/// on the process environment.
fn all_with(extras: &'static [Station]) -> impl Iterator<Item = &'static Station> {
    STATIONS.iter().chain(extras.iter())
}

/// Resolve inside an explicit extras set; production passes the parsed ones.
fn resolve_in(input: &str, extras: &'static [Station]) -> Option<&'static Station> {
    let needle = input.trim().to_ascii_lowercase();
    if needle.is_empty() {
        return None;
    }
    all_with(extras).find(|station| {
        station.id.eq_ignore_ascii_case(needle.as_str())
            || station.name.to_ascii_lowercase() == needle
    })
}

/// Display names for an explicit extras set.
fn names_of(extras: &'static [Station]) -> Vec<&'static str> {
    all_with(extras).map(|station| station.name).collect()
}

/// Multi-line list for an explicit extras set.
fn summary_of(extras: &'static [Station]) -> String {
    all_with(extras)
        .map(|station| format!("• **{}** — {}", station.name, station.genre))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Leaks an owned string so it can live in a [`Station`].
///
/// [`Station`] stores `&'static str` and only the strings from
/// `DISCORD_BOT_RADIO_EXTRA` go through here, once per process thanks to
/// [`EXTRA_STATIONS`], so the leak is bounded by the number of configured
/// stations.
fn leak(value: String) -> &'static str {
    Box::leak(value.into_boxed_str())
}

/// Parses `DISCORD_BOT_RADIO_EXTRA` entries, dropping invalid ones.
///
/// Each entry must have four `|`-separated fields (`id|name|genre|url`); ids
/// must be non-empty and unique among `base_ids` and the accepted entries
/// (case-insensitively), and the URL must start with `http://` or
/// `https://`.
fn parse_extra_entries(input: &str, base_ids: &[&str]) -> Vec<(String, String, String, String)> {
    let mut entries = Vec::new();
    let mut seen_ids: Vec<&str> = Vec::new();
    for (index, raw) in input.split(';').enumerate() {
        let raw = raw.trim();
        if raw.is_empty() {
            continue;
        }
        let fields: Vec<&str> = raw.split('|').map(str::trim).collect();
        if fields.len() != 4 {
            tracing::warn!(
                position = index + 1,
                "DISCORD_BOT_RADIO_EXTRA: expected 4 fields (id|name|genre|url); entry ignored"
            );
            continue;
        }
        let (id, name, genre, url) = (fields[0], fields[1], fields[2], fields[3]);
        if id.is_empty() || name.is_empty() {
            tracing::warn!(
                position = index + 1,
                "DISCORD_BOT_RADIO_EXTRA: id and name must not be empty; entry ignored"
            );
            continue;
        }
        if !url.starts_with("http://") && !url.starts_with("https://") {
            tracing::warn!(
                position = index + 1,
                id,
                "DISCORD_BOT_RADIO_EXTRA: url must start with http:// or https://; entry ignored"
            );
            continue;
        }
        let duplicate = base_ids
            .iter()
            .copied()
            .chain(seen_ids.iter().copied())
            .any(|known| known.eq_ignore_ascii_case(id));
        if duplicate {
            tracing::warn!(
                position = index + 1,
                id,
                "DISCORD_BOT_RADIO_EXTRA: duplicate station id; entry ignored"
            );
            continue;
        }
        seen_ids.push(id);
        entries.push((
            id.to_owned(),
            name.to_owned(),
            genre.to_owned(),
            url.to_owned(),
        ));
    }
    entries
}

/// Resolve a station by id or display name, case-insensitively.
pub fn resolve(input: &str) -> Option<&'static Station> {
    resolve_in(input, extras())
}

/// Display names, for autocomplete.
pub fn names() -> Vec<&'static str> {
    names_of(extras())
}

/// Multi-line list for the radio embed.
pub fn summary() -> String {
    summary_of(extras())
}

#[cfg(test)]
mod tests {
    use super::{names_of, parse_extra_entries, resolve_in, summary_of, Station, STATIONS};
    use std::collections::HashSet;

    #[test]
    fn stations_are_well_formed_and_unique() {
        let mut ids = HashSet::new();
        let mut seen_names = HashSet::new();
        let mut urls = HashSet::new();
        for station in STATIONS {
            assert!(ids.insert(station.id), "duplicate id {}", station.id);
            assert!(
                seen_names.insert(station.name),
                "duplicate name {}",
                station.name
            );
            assert!(urls.insert(station.url), "duplicate url {}", station.url);
            assert!(station.url.starts_with("https://"), "{}", station.url);
            assert!(station.url.len() > "https://".len(), "{}", station.url);
            assert!(!station.name.trim().is_empty());
        }
        // The env-independent path: no extras injected.
        assert_eq!(names_of(&[]).len(), STATIONS.len());
        assert_eq!(summary_of(&[]).lines().count(), STATIONS.len());
    }

    #[test]
    fn resolves_by_id_or_name() {
        assert_eq!(
            resolve_in("KEXP", &[]).map(|station| station.id),
            Some("kexp")
        );
        assert_eq!(
            resolve_in(" radio paradise ", &[]).map(|station| station.id),
            Some("paradise")
        );
        assert!(resolve_in("no-existe", &[]).is_none());
        assert!(resolve_in("", &[]).is_none());
    }

    #[test]
    fn extra_stations_join_names_summary_and_resolution() {
        static EXTRAS: [Station; 1] = [Station {
            id: "lofi",
            name: "Lo-Fi Gaming",
            genre: "lofi",
            url: "https://example.com/lofi",
        }];
        assert_eq!(names_of(&EXTRAS).len(), STATIONS.len() + 1);
        assert_eq!(
            resolve_in("LOFI", &EXTRAS).map(|station| station.id),
            Some("lofi")
        );
        assert_eq!(
            resolve_in("lo-fi gaming", &EXTRAS).map(|station| station.id),
            Some("lofi")
        );
        assert!(summary_of(&EXTRAS).contains("Lo-Fi Gaming"));
    }

    #[test]
    fn parses_valid_extra_entry() {
        let entries = parse_extra_entries(
            "lofi|Lo-Fi Gaming|lofi|https://stream.laut.fm/lofi",
            &["kexp"],
        );
        assert_eq!(
            entries,
            vec![(
                "lofi".to_owned(),
                "Lo-Fi Gaming".to_owned(),
                "lofi".to_owned(),
                "https://stream.laut.fm/lofi".to_owned()
            )]
        );
    }

    #[test]
    fn rejects_entries_without_four_fields() {
        assert!(parse_extra_entries("", &[]).is_empty());
        assert!(parse_extra_entries("lofi|Lo-Fi Gaming|lofi", &[]).is_empty());
        assert!(parse_extra_entries("a|b|c|d|e", &[]).is_empty());
    }

    #[test]
    fn rejects_empty_id_or_name_and_non_http_urls() {
        assert!(parse_extra_entries("|Nombre|g|https://example.com/a", &[]).is_empty());
        assert!(parse_extra_entries("id||g|https://example.com/a", &[]).is_empty());
        assert!(parse_extra_entries("id|Nombre|g|ftp://example.com/a", &[]).is_empty());
        assert!(parse_extra_entries("id|Nombre|g|example.com/a", &[]).is_empty());
        assert_eq!(
            parse_extra_entries("id|Nombre|g|http://example.com/a", &[]).len(),
            1
        );
    }

    #[test]
    fn rejects_duplicate_ids_case_insensitively() {
        assert!(parse_extra_entries("kexp|Otra|g|https://example.com/a", &["kexp"]).is_empty());
        let entries = parse_extra_entries(
            "lofi|Primera|g|https://example.com/a;LOFI|Segunda|g|https://example.com/b",
            &[],
        );
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].1, "Primera");
    }

    #[test]
    fn trims_spaces_and_ignores_empty_segments() {
        let entries = parse_extra_entries(
            " lofi | Lo-Fi Gaming | chill | https://stream.laut.fm/lofi ;; ",
            &[],
        );
        assert_eq!(
            entries,
            vec![(
                "lofi".to_owned(),
                "Lo-Fi Gaming".to_owned(),
                "chill".to_owned(),
                "https://stream.laut.fm/lofi".to_owned()
            )]
        );
    }
}
