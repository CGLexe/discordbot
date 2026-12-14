//! Slash command that offers YouTube results in a select menu.

use poise::CreateReply;

use crate::audio::loader::search_tracks;
use crate::audio::query::classify;
use crate::audio::voice::{channel_is_cached, current_voice_channel};
use crate::error::BotError;
use crate::state::BotData;
use crate::ui::embeds;
use crate::ui::search::{search_rows, MAX_RESULTS};

/// Busca en YouTube y elige el resultado desde un menú.
#[poise::command(slash_command, guild_only)]
pub async fn search(
    ctx: poise::Context<'_, BotData, BotError>,
    #[description = "URL de YouTube o término de búsqueda"]
    #[autocomplete = "crate::autocomplete::play_query"]
    query: String,
) -> Result<(), BotError> {
    let guild_id = ctx
        .guild_id()
        .ok_or_else(|| BotError::Voice("this command must be used in a guild".to_owned()))?;
    let channel_id = current_voice_channel(ctx.cache(), guild_id, ctx.author().id)
        .ok_or(BotError::NotInVoice)?;
    if !channel_is_cached(ctx.cache(), guild_id, channel_id) {
        return Err(BotError::Voice("voice channel is not available".to_owned()));
    }

    ctx.defer_ephemeral().await?;
    let query = classify(&query)?;
    let tracks = search_tracks(&ctx.data().lavalink, guild_id.get(), &query, MAX_RESULTS).await?;
    if tracks.is_empty() {
        ctx.send(CreateReply::default().ephemeral(true).embed(embeds::error(
            "No se encontraron resultados",
            "Ninguna pista coincide con tu búsqueda.",
        )))
        .await?;
        return Ok(());
    }

    let rows = search_rows(guild_id.get(), &tracks);
    ctx.send(
        CreateReply::default()
            .ephemeral(true)
            .embed(embeds::info(
                "Resultados de búsqueda",
                "Elige una pista del menú para reproducirla o añadirla a la cola.",
            ))
            .components(rows),
    )
    .await?;
    Ok(())
}
