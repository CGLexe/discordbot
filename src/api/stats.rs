//! Per-user listening statistics (milestone M2).
//!
//! The aggregate lives in [`crate::stats::StatsStore`], shared with the
//! `/stats` slash command. The endpoint never creates data: an unknown user is
//! a valid answer of zeros, so Studio renders an empty dashboard instead of
//! handling a 404.

use axum::extract::State;
use axum::Json;
use serde::Serialize;

use super::library::UserPath;
use super::ApiState;
use crate::stats::UserStats;

/// Maximum artists returned per user.
pub const TOP_ARTISTS: usize = 5;

/// Plays of one artist.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ArtistPlaysDto {
    pub name: String,
    pub plays: u32,
}

/// Body of `GET /api/v1/users/{id}/stats`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct StatsDto {
    pub tracks_played: u64,
    pub seconds_listened: u64,
    pub completed: u64,
    pub skipped: u64,
    pub streak: u32,
    pub top_artists: Vec<ArtistPlaysDto>,
}

impl StatsDto {
    /// Project a stored aggregate, ranking its artists by plays.
    #[must_use]
    pub fn from_stats(stats: Option<UserStats>) -> Self {
        let Some(stats) = stats else {
            return Self::default();
        };
        let mut artists = stats.artists.into_iter().collect::<Vec<_>>();
        artists.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        Self {
            tracks_played: stats.tracks_played,
            seconds_listened: stats.seconds_listened,
            completed: stats.completed,
            skipped: stats.skipped,
            streak: stats.streak,
            top_artists: artists
                .into_iter()
                .take(TOP_ARTISTS)
                .map(|(name, plays)| ArtistPlaysDto { name, plays })
                .collect(),
        }
    }
}

/// Read one user's listening statistics; unknown users answer with zeros.
pub async fn user_stats(State(state): State<ApiState>, UserPath(user): UserPath) -> Json<StatsDto> {
    Json(StatsDto::from_stats(state.stats.get(&user.to_string())))
}

#[cfg(test)]
mod tests {
    use super::{StatsDto, TOP_ARTISTS};
    use crate::stats::UserStats;
    use std::collections::HashMap;

    #[test]
    fn an_unknown_user_is_zeroes_and_no_artists() {
        let dto = StatsDto::from_stats(None);
        assert_eq!(dto, StatsDto::default());
        assert!(dto.top_artists.is_empty());
    }

    #[test]
    fn ranks_artists_by_plays_and_keeps_the_top_five() {
        let artists = (0..8)
            .map(|index| (format!("Artist {index}"), index + 1))
            .collect::<HashMap<_, _>>();
        let dto = StatsDto::from_stats(Some(UserStats {
            tracks_played: 36,
            seconds_listened: 3600,
            completed: 30,
            skipped: 6,
            streak: 2,
            artists,
        }));
        assert_eq!(dto.tracks_played, 36);
        assert_eq!(dto.seconds_listened, 3600);
        assert_eq!(dto.top_artists.len(), TOP_ARTISTS);
        assert_eq!(dto.top_artists[0].name, "Artist 7");
        assert_eq!(dto.top_artists[0].plays, 8);
        assert_eq!(dto.top_artists[4].name, "Artist 3");
    }

    #[test]
    fn ties_are_broken_by_name() {
        let dto = StatsDto::from_stats(Some(UserStats {
            artists: HashMap::from([
                ("Zeta".to_owned(), 2),
                ("Alfa".to_owned(), 2),
                ("Beta".to_owned(), 3),
            ]),
            ..UserStats::default()
        }));
        let names = dto
            .top_artists
            .iter()
            .map(|artist| artist.name.as_str())
            .collect::<Vec<_>>();
        assert_eq!(names, vec!["Beta", "Alfa", "Zeta"]);
    }
}
