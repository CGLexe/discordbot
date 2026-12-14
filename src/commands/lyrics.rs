//! Fetch and display song lyrics from LRCLIB.

use poise::CreateReply;

use crate::audio::live_lyrics;
use crate::error::BotError;
use crate::lyrics::{self, LyricsOutcome, MAX_EMBEDS_PER_MESSAGE};
use crate::state::BotData;
use crate::ui::embeds;

/// Obtén la letra de la pista actual o de una búsqueda personalizada.
#[poise::command(slash_command, guild_only)]
pub async fn lyrics(
    ctx: poise::Context<'_, BotData, BotError>,
    #[description = "Título de la canción o 'Artista - Título' (por defecto, la pista actual)"]
    query: Option<String>,
) -> Result<(), BotError> {
    let guild_id = ctx
        .guild_id()
        .ok_or_else(|| BotError::Voice("this command must be used in a guild".to_owned()))?;

    ctx.defer().await?;

    let data = ctx.data();
    // Set when the lyrics come from the playing track and can follow it.
    let mut live: Option<(String, u64)> = None;
    let (track_name, artist_name) = if let Some(user_query) = query {
        if user_query.trim().is_empty() {
            return Err(BotError::InvalidQuery("query cannot be empty".to_owned()));
        }
        lyrics::parse_query(&user_query)
    } else {
        // Default to current track.
        let Some(player_ctx) = data.lavalink.get_player_context(guild_id.get()) else {
            ctx.send(CreateReply::default().embed(embeds::info(
                "No hay ninguna pista reproduciéndose",
                "Proporciona una búsqueda, p. ej. `/lyrics Bohemian Rhapsody Queen`",
            )))
            .await?;
            return Ok(());
        };
        let player = player_ctx
            .get_player()
            .await
            .map_err(|e| BotError::Lavalink(e.to_string()))?;
        let Some(track) = player.track else {
            ctx.send(CreateReply::default().embed(embeds::info(
                "No hay ninguna pista reproduciéndose",
                "Proporciona una búsqueda, p. ej. `/lyrics Bohemian Rhapsody Queen`",
            )))
            .await?;
            return Ok(());
        };
        if !track.info.is_stream {
            live = Some((track.info.identifier.clone(), player.state.position));
        }
        (track.info.title, track.info.author)
    };

    let outcome = data.lyrics.fetch(&track_name, &artist_name).await?;

    match outcome {
        LyricsOutcome::Found(record) => {
            // Synced lyrics for the playing track are shown live instead.
            if let Some((identifier, position)) = live {
                if let Some(lines) = record.synced_lyrics.as_deref().map(lyrics::parse_lrc) {
                    if !lines.is_empty() {
                        let index = lyrics::line_index(&lines, position).unwrap_or(0);
                        let handle = ctx
                            .send(
                                CreateReply::default()
                                    .embed(live_lyrics::live_embed(&lines, index)),
                            )
                            .await?;
                        let message = handle.message().await?;
                        let control = data.guild_states.session(guild_id.get()).lyrics.clone();
                        live_lyrics::spawn(live_lyrics::LiveTask {
                            control: &control,
                            http: ctx.serenity_context().http.clone(),
                            client: data.lavalink.clone(),
                            guild_id,
                            channel_id: ctx.channel_id(),
                            message_id: message.id,
                            track_identifier: identifier,
                            lines,
                        });
                        return Ok(());
                    }
                }
            }

            if record.instrumental && record.plain_lyrics.is_empty() {
                ctx.send(CreateReply::default().embed(embeds::info(
                    "Pista instrumental",
                    format!(
                        "**{}** de {} no tiene letra.",
                        record.track_name, record.artist_name
                    ),
                )))
                .await?;
                return Ok(());
            }

            let chunks =
                lyrics::chunk_lyrics(&record.plain_lyrics, lyrics::EMBED_DESCRIPTION_LIMIT);
            if chunks.is_empty() {
                ctx.send(CreateReply::default().embed(embeds::info(
                    "No se encontró letra",
                    format!(
                        "**{}** de {} no tiene letra.",
                        record.track_name, record.artist_name
                    ),
                )))
                .await?;
                return Ok(());
            }

            let mut reply = CreateReply::default();
            let total = chunks.len();
            let display_total = total.min(MAX_EMBEDS_PER_MESSAGE);

            for (index, chunk) in chunks.into_iter().enumerate() {
                if index >= MAX_EMBEDS_PER_MESSAGE {
                    break;
                }
                let title = if index == 0 {
                    if record.artist_name.is_empty() {
                        format!("Letra — {}", record.track_name)
                    } else {
                        format!("Letra — {} • {}", record.track_name, record.artist_name)
                    }
                } else {
                    format!("Letra (parte {} de {})", index + 1, display_total)
                };

                let mut embed = embeds::info(&title, chunk);
                if index == display_total - 1 && total > MAX_EMBEDS_PER_MESSAGE {
                    embed = embed.footer(serenity::all::CreateEmbedFooter::new(format!(
                        "Mostrando {} de {} partes • Fuente: LRCLIB",
                        display_total, total
                    )));
                } else if index == display_total - 1 {
                    embed = embed.footer(serenity::all::CreateEmbedFooter::new("Fuente: LRCLIB"));
                }
                reply = reply.embed(embed);
            }

            ctx.send(reply).await?;
        }
        LyricsOutcome::NotFound => {
            ctx.send(CreateReply::default().embed(embeds::error(
                "No se encontró letra",
                format!(
                    "No se pudo encontrar la letra de **{}**{}",
                    track_name,
                    if artist_name.is_empty() {
                        String::new()
                    } else {
                        format!(" de {}", artist_name)
                    }
                ),
            )))
            .await?;
        }
        LyricsOutcome::RateLimited => {
            ctx.send(CreateReply::default().embed(embeds::error(
                "El servicio de letras está ocupado",
                "Inténtalo de nuevo en unos segundos.",
            )))
            .await?;
        }
    }

    Ok(())
}
