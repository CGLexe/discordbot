use std::collections::VecDeque;

use lavalink_rs::model::track::TrackData;
use poise::CreateReply;
use serenity::all::{CreateActionRow, CreateEmbed};
use serenity::model::id::GuildId;

use crate::audio::loader::{track_duration, track_url};
use crate::error::BotError;
use crate::playback::ops::require_same_voice;
use crate::queue::{
    clamp_page, jump_plan, move_indices, page_bounds, page_count, reordered, shuffle, time_seed,
    zero_based,
};
use crate::state::{BotData, LoopMode};
use crate::ui::components::queue_rows;
use crate::ui::embeds::{self, QueueEntryView};

/// Owned display data for one queue row.
pub type Row = (String, String, String, Option<std::time::Duration>);

fn requester_of(track: &TrackData) -> String {
    track
        .user_data
        .as_ref()
        .and_then(|data| data.get("requester"))
        .and_then(|value| value.as_str())
        .unwrap_or("Usuario desconocido")
        .to_owned()
}

fn row_of(track: &TrackData) -> Row {
    (
        track.info.title.clone(),
        track_url(track),
        requester_of(track),
        track_duration(track),
    )
}

/// Owned snapshot of everything needed to render any queue page.
pub struct QueueSnapshot {
    pub current: Option<Row>,
    pub rows: Vec<Row>,
    pub total: usize,
}

/// Total playable time of the current track plus every queued row.
///
/// Streams and unknown durations are skipped; an all-stream queue reports
/// `None` instead of a misleading zero.
pub fn total_duration_ms(current: Option<&Row>, rows: &[Row]) -> Option<u64> {
    let total = current
        .into_iter()
        .chain(rows.iter())
        .filter_map(|row| row.3)
        .map(|duration| duration.as_millis() as u64)
        .fold(0u64, u64::saturating_add);
    (total > 0).then_some(total)
}

/// Read the current track and queued rows from Lavalink.
pub async fn collect_snapshot(
    data: &BotData,
    guild_id: GuildId,
) -> Result<QueueSnapshot, BotError> {
    let (current, queued) = match data.lavalink.get_player_context(guild_id.get()) {
        Some(player_ctx) => {
            let player = player_ctx
                .get_player()
                .await
                .map_err(|error| BotError::Lavalink(error.to_string()))?;
            let queued = player_ctx
                .get_queue()
                .get_queue()
                .await
                .map_err(|error| BotError::Lavalink(error.to_string()))?;
            (player.track, queued)
        }
        None => (None, VecDeque::new()),
    };
    Ok(QueueSnapshot {
        current: current.as_ref().map(row_of),
        total: queued.len(),
        rows: queued.iter().map(|item| row_of(&item.track)).collect(),
    })
}

/// Render a bounded queue page and its navigation buttons for a guild.
pub fn render_page_for(
    snapshot: &QueueSnapshot,
    page: usize,
    guild_id: u64,
) -> (CreateEmbed, Vec<CreateActionRow>) {
    let pages = page_count(snapshot.total);
    let page = clamp_page(page, pages);
    let (start, end) = page_bounds(page, snapshot.total);
    let current_view = snapshot.current.as_ref().map(view_of);
    let visible: Vec<QueueEntryView<'_>> = snapshot.rows[start..end].iter().map(view_of).collect();
    let mut embed = embeds::queue(current_view.as_ref(), &visible, snapshot.total);
    let duration = match total_duration_ms(snapshot.current.as_ref(), &snapshot.rows) {
        Some(ms) => format!(" | {}", crate::utils::format_duration_ms(ms)),
        None => String::new(),
    };
    embed = embed.footer(serenity::all::CreateEmbedFooter::new(format!(
        "Página {page} de {pages} | {} pistas en la cola{duration}",
        snapshot.total
    )));
    (embed, queue_rows(guild_id, page as u64, pages as u64))
}

fn view_of(row: &Row) -> QueueEntryView<'_> {
    QueueEntryView {
        title: &row.0,
        url: Some(&row.1),
        requester: &row.2,
        duration: row.3,
    }
}

/// Muestra la pista actual y la primera página de las pistas en la cola.
#[poise::command(slash_command, guild_only)]
pub async fn queue(ctx: poise::Context<'_, BotData, BotError>) -> Result<(), BotError> {
    let guild_id = command_guild(ctx)?;
    let data = ctx.data();
    let snapshot = collect_snapshot(data, guild_id).await?;
    let (embed, rows) = render_page_for(&snapshot, 1, guild_id.get());

    ctx.send(CreateReply::default().embed(embed).components(rows))
        .await?;
    Ok(())
}

fn command_guild(
    ctx: poise::Context<'_, BotData, BotError>,
) -> Result<serenity::model::id::GuildId, BotError> {
    ctx.guild_id()
        .ok_or_else(|| BotError::Voice("this command must be used in a guild".to_owned()))
}

/// Elimina una pista de la cola por su posición (empezando en 1).
#[poise::command(slash_command, guild_only)]
pub async fn queueremove(
    ctx: poise::Context<'_, BotData, BotError>,
    #[description = "Posición en la cola que se eliminará, empezando en 1"] index: u16,
) -> Result<(), BotError> {
    let guild_id = command_guild(ctx)?;
    require_same_voice(
        ctx.cache(),
        guild_id,
        ctx.author().id,
        ctx.cache().current_user().id,
    )?;

    let data = ctx.data();
    let lock = data.guild_lock(guild_id).await;
    let _guard = lock.lock().await;
    let player_ctx = data
        .lavalink
        .get_player_context(guild_id.get())
        .ok_or(BotError::QueueEmpty)?;
    let queue_ref = player_ctx.get_queue();
    let queued = queue_ref
        .get_queue()
        .await
        .map_err(|error| BotError::Lavalink(error.to_string()))?;
    let zero_based = zero_based(usize::from(index), queued.len())?;
    queue_ref
        .remove(zero_based)
        .map_err(|error| BotError::Lavalink(error.to_string()))?;
    drop(_guard);

    ctx.send(CreateReply::default().embed(embeds::success(
        "Pista eliminada",
        format!("Se eliminó la entrada #{} de la cola.", zero_based + 1),
    )))
    .await?;
    Ok(())
}

/// Reproduce de inmediato una pista de la cola por su posición (empezando en 1).
#[poise::command(slash_command, guild_only)]
pub async fn queuejump(
    ctx: poise::Context<'_, BotData, BotError>,
    #[description = "Posición en la cola que se reproducirá a continuación, empezando en 1"] index: u16,
) -> Result<(), BotError> {
    let guild_id = command_guild(ctx)?;
    crate::commands::require_dj(ctx, guild_id).await?;
    require_same_voice(
        ctx.cache(),
        guild_id,
        ctx.author().id,
        ctx.cache().current_user().id,
    )?;

    let data = ctx.data();
    let lock = data.guild_lock(guild_id).await;
    let _guard = lock.lock().await;
    let player_ctx = data
        .lavalink
        .get_player_context(guild_id.get())
        .ok_or(BotError::QueueEmpty)?;
    let queue_ref = player_ctx.get_queue();
    let queued = queue_ref
        .get_queue()
        .await
        .map_err(|error| BotError::Lavalink(error.to_string()))?;
    let (target, rest) = jump_plan(queued, usize::from(index))?;
    let title = target.track.info.title.clone();
    queue_ref
        .replace(rest)
        .map_err(|error| BotError::Lavalink(error.to_string()))?;
    queue_ref
        .push_to_front(target)
        .map_err(|error| BotError::Lavalink(error.to_string()))?;
    player_ctx
        .skip()
        .map_err(|error| BotError::Lavalink(error.to_string()))?;
    {
        let session = data.guild_states.session(guild_id.get());
        session.details.lock().await.bump_control_generation();
    }
    drop(_guard);

    ctx.send(CreateReply::default().embed(embeds::success(
        "Pista movida al frente",
        format!("Reproduciendo **{}**.", crate::utils::truncate(&title, 80)),
    )))
    .await?;
    Ok(())
}

/// Mueve una pista de la cola de una posición a otra (empezando en 1).
#[poise::command(slash_command, guild_only)]
pub async fn queuemove(
    ctx: poise::Context<'_, BotData, BotError>,
    #[description = "Posición actual en la cola, empezando en 1"] from: u16,
    #[description = "Nueva posición en la cola, empezando en 1"] to: u16,
) -> Result<(), BotError> {
    let guild_id = command_guild(ctx)?;
    require_same_voice(
        ctx.cache(),
        guild_id,
        ctx.author().id,
        ctx.cache().current_user().id,
    )?;

    let data = ctx.data();
    let lock = data.guild_lock(guild_id).await;
    let _guard = lock.lock().await;
    let player_ctx = data
        .lavalink
        .get_player_context(guild_id.get())
        .ok_or(BotError::QueueEmpty)?;
    let queue_ref = player_ctx.get_queue();
    let queued = queue_ref
        .get_queue()
        .await
        .map_err(|error| BotError::Lavalink(error.to_string()))?;
    let (from_index, to_index) = move_indices(queued.len(), usize::from(from), usize::from(to))?;
    queue_ref
        .replace(reordered(queued, from_index, to_index))
        .map_err(|error| BotError::Lavalink(error.to_string()))?;
    drop(_guard);

    ctx.send(CreateReply::default().embed(embeds::success(
        "Cola reordenada",
        format!("Se movió la entrada #{from} a #{to}."),
    )))
    .await?;
    Ok(())
}

/// Vacía la cola sin salir del canal de voz.
#[poise::command(slash_command, guild_only)]
pub async fn queueclear(ctx: poise::Context<'_, BotData, BotError>) -> Result<(), BotError> {
    let guild_id = command_guild(ctx)?;
    crate::commands::require_dj(ctx, guild_id).await?;
    require_same_voice(
        ctx.cache(),
        guild_id,
        ctx.author().id,
        ctx.cache().current_user().id,
    )?;

    let data = ctx.data();
    let lock = data.guild_lock(guild_id).await;
    let _guard = lock.lock().await;
    if let Some(player_ctx) = data.lavalink.get_player_context(guild_id.get()) {
        player_ctx
            .get_queue()
            .clear()
            .map_err(|error| BotError::Lavalink(error.to_string()))?;
    }
    data.guild_states
        .session(guild_id.get())
        .loop_control
        .clear_snapshot();
    drop(_guard);

    ctx.send(CreateReply::default().embed(embeds::success(
        "Cola vaciada",
        "Se eliminaron todas las pistas de la cola. La pista actual sigue reproduciéndose.",
    )))
    .await?;
    Ok(())
}

/// Aleatoriza el orden de las próximas pistas.
#[poise::command(slash_command, guild_only)]
pub async fn shuffleq(ctx: poise::Context<'_, BotData, BotError>) -> Result<(), BotError> {
    let guild_id = command_guild(ctx)?;
    require_same_voice(
        ctx.cache(),
        guild_id,
        ctx.author().id,
        ctx.cache().current_user().id,
    )?;

    let data = ctx.data();
    let lock = data.guild_lock(guild_id).await;
    let _guard = lock.lock().await;
    let player_ctx = data
        .lavalink
        .get_player_context(guild_id.get())
        .ok_or(BotError::QueueEmpty)?;

    // Shuffling injected loop copies would break marker-based replenishment.
    if data
        .guild_states
        .session(guild_id.get())
        .loop_control
        .mode()
        != LoopMode::Off
    {
        return Err(BotError::Voice(
            "turn off loop mode before shuffling".to_owned(),
        ));
    }

    let queue_ref = player_ctx.get_queue();
    let mut queued = queue_ref
        .get_queue()
        .await
        .map_err(|error| BotError::Lavalink(error.to_string()))?;
    if queued.len() < 2 {
        return Err(BotError::QueueEmpty);
    }
    let count = queued.len();
    shuffle(&mut queued, time_seed());
    queue_ref
        .replace(queued)
        .map_err(|error| BotError::Lavalink(error.to_string()))?;
    drop(_guard);

    ctx.send(CreateReply::default().embed(embeds::success(
        "Cola aleatorizada",
        format!("Se aleatorizaron {count} pistas próximas."),
    )))
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{total_duration_ms, Row};
    use std::time::Duration;

    fn row(ms: Option<u64>) -> Row {
        (
            "Title".to_owned(),
            "https://example.com".to_owned(),
            "requester".to_owned(),
            ms.map(Duration::from_millis),
        )
    }

    #[test]
    fn sums_current_and_queued_durations() {
        let current = row(Some(180_000));
        let rows = vec![row(Some(120_000)), row(None), row(Some(60_000))];
        assert_eq!(total_duration_ms(Some(&current), &rows), Some(360_000));
    }

    #[test]
    fn reports_none_when_nothing_has_a_duration() {
        let current = row(None);
        assert_eq!(total_duration_ms(Some(&current), &[row(None)]), None);
        assert_eq!(total_duration_ms(None, &[]), None);
    }
}
