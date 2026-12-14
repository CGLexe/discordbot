//! Live synced-lyrics display.
//!
//! One task per guild edits a single message every few seconds with the line
//! that matches the player position. The task stops by itself when the track
//! changes or disappears, and a new `/lyrics` run cancels the previous one.

use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;

use lavalink_rs::prelude::LavalinkClient;
use serenity::http::Http;
use serenity::model::id::{ChannelId, GuildId, MessageId};
use tokio::task::JoinHandle;

use crate::lyrics::{line_index, window, LyricLine};

/// How often the player position is checked.
pub const TICK: Duration = Duration::from_secs(3);
/// Lines shown before and after the active one.
pub const BEFORE: usize = 2;
pub const AFTER: usize = 2;

/// Cancellable handle for the guild's live-lyrics task.
#[derive(Debug, Clone, Default)]
pub struct LyricsControl {
    task: Arc<StdMutex<Option<JoinHandle<()>>>>,
}

impl LyricsControl {
    /// Cancel the running task, if any.
    pub fn cancel(&self) {
        if let Some(handle) = self
            .task
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take()
        {
            handle.abort();
        }
    }

    /// Replace the running task with a new one.
    fn start(&self, handle: JoinHandle<()>) {
        // Take, abort and store under one lock so two concurrent /lyrics runs
        // cannot both leave a task alive.
        let mut slot = self.task.lock().unwrap_or_else(|error| error.into_inner());
        if let Some(previous) = slot.take() {
            previous.abort();
        }
        *slot = Some(handle);
    }
}

/// Embed shown while the lyrics follow the playback.
pub fn live_embed(lines: &[LyricLine], index: usize) -> serenity::builder::CreateEmbed {
    crate::ui::embeds::info("Letra en vivo", window(lines, index, BEFORE, AFTER)).footer(
        serenity::builder::CreateEmbedFooter::new("Se actualiza con la posición de reproducción"),
    )
}

/// Everything the live task needs to follow one message.
pub struct LiveTask<'a> {
    pub control: &'a LyricsControl,
    pub http: Arc<Http>,
    pub client: LavalinkClient,
    pub guild_id: GuildId,
    pub channel_id: ChannelId,
    pub message_id: MessageId,
    pub track_identifier: String,
    pub lines: Vec<LyricLine>,
}

/// Spawn the live task for one message. Replaces any previous task.
pub fn spawn(task: LiveTask<'_>) {
    let LiveTask {
        control,
        http,
        client,
        guild_id,
        channel_id,
        message_id,
        track_identifier,
        lines,
    } = task;
    let handle = tokio::spawn(async move {
        let mut last: Option<usize> = None;
        loop {
            tokio::time::sleep(TICK).await;
            let Some(player_ctx) = client.get_player_context(guild_id.get()) else {
                break;
            };
            let Ok(player) = player_ctx.get_player().await else {
                break;
            };
            let Some(track) = player.track else {
                break;
            };
            if track.info.identifier != track_identifier {
                break;
            }
            let index = line_index(&lines, player.state.position);
            if index == last {
                continue;
            }
            last = index;
            let Some(index) = index else {
                continue;
            };
            let edit = serenity::builder::EditMessage::new().embed(live_embed(&lines, index));
            if http
                .edit_message(channel_id, message_id, &edit, Vec::new())
                .await
                .is_err()
            {
                break;
            }
        }
    });
    control.start(handle);
}
