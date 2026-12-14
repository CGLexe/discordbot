//! Per-user listening statistics shown as an embed.

use poise::CreateReply;
use serenity::model::id::UserId;
use serenity::model::user::User;

use crate::error::BotError;
use crate::i18n::{stats_text, StatsKey};
use crate::state::BotData;
use crate::ui::embeds;
use crate::utils::{format_duration_ms, truncate};

/// Find a user's aggregate: by the stable Discord id first, then by the
/// display name, where tracks without an id are still stored.
fn find_stats(
    store: &crate::stats::StatsStore,
    user_id: UserId,
    name: &str,
) -> Option<crate::stats::UserStats> {
    store
        .get(&user_id.get().to_string())
        .or_else(|| store.get(name))
}

/// Muestra tus estadísticas de escucha o las de otro miembro.
#[poise::command(slash_command, guild_only)]
pub async fn stats(
    ctx: poise::Context<'_, BotData, BotError>,
    #[description = "Miembro del servidor (por defecto, tú)"] usuario: Option<User>,
) -> Result<(), BotError> {
    let target = usuario.as_ref().unwrap_or_else(|| ctx.author());
    let locale = crate::commands::guild_locale(ctx.data(), ctx.guild_id());
    let stats = find_stats(&ctx.data().stats, target.id, &target.name);

    let mut embed = embeds::info(
        stats_text(locale, StatsKey::Title),
        format!("<@{}>", target.id),
    );
    match stats.filter(|stats| stats.tracks_played > 0) {
        Some(stats) => {
            let mut artists = stats.artists.iter().collect::<Vec<_>>();
            artists.sort_by(|a, b| b.1.cmp(a.1).then_with(|| a.0.cmp(b.0)));
            let top = artists
                .iter()
                .take(5)
                .enumerate()
                .map(|(index, (name, count))| {
                    format!("{}. **{}** — {count}", index + 1, truncate(name, 60))
                })
                .collect::<Vec<_>>()
                .join("\n");
            let top = if top.is_empty() {
                stats_text(locale, StatsKey::NoArtists).to_owned()
            } else {
                top
            };
            embed = embed
                .field(
                    stats_text(locale, StatsKey::TracksPlayed),
                    stats.tracks_played.to_string(),
                    true,
                )
                .field(
                    stats_text(locale, StatsKey::TimeListened),
                    format_duration_ms(stats.seconds_listened.saturating_mul(1000)),
                    true,
                )
                .field(
                    stats_text(locale, StatsKey::Completed),
                    stats.completed.to_string(),
                    true,
                )
                .field(
                    stats_text(locale, StatsKey::Skipped),
                    stats.skipped.to_string(),
                    true,
                )
                .field(
                    stats_text(locale, StatsKey::Streak),
                    stats.streak.to_string(),
                    true,
                )
                .field(stats_text(locale, StatsKey::TopArtists), top, false);
        }
        None => {
            embed = embed.description(format!(
                "<@{}>\n{}",
                target.id,
                stats_text(locale, StatsKey::Empty)
            ));
        }
    }

    ctx.send(CreateReply::default().embed(embed)).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::find_stats;
    use crate::stats::StatsStore;
    use serenity::model::id::UserId;
    use std::time::{Duration, Instant};

    #[test]
    fn looks_users_up_by_id_then_name() {
        let dir =
            std::env::temp_dir().join(format!("discordbot-stats-command-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = StatsStore::load(dir.join("stats.json"));
        let now = Instant::now();

        // Legacy entry stored under the name: still found without an id.
        store.begin(1, "ana".to_owned(), "Artist".to_owned(), 10_000, now);
        store
            .finish(1, now + Duration::from_secs(5), false)
            .expect("persist");
        assert!(find_stats(&store, UserId::new(42), "ana").is_some());

        // An entry keyed by the id wins over the name.
        store.begin(1, "42".to_owned(), "Artist".to_owned(), 10_000, now);
        store
            .finish(1, now + Duration::from_secs(5), true)
            .expect("persist");
        let stats = find_stats(&store, UserId::new(42), "ana").expect("found");
        assert_eq!(stats.completed, 1);
        assert_eq!(stats.tracks_played, 1);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
