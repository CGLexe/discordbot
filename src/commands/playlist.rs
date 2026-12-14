use poise::CreateReply;
use serenity::all::CreateAttachment;
use serenity::model::id::GuildId;

use crate::audio::loader::{load_tracks, LoadedTracks};
use crate::audio::query::classify;
use crate::audio::voice::{channel_is_cached, current_voice_channel, ensure_player_context};
use crate::error::BotError;
use crate::playlists::{
    normalize_name, PlaylistError, SaveError, SavedTrack, MAX_TRACKS_PER_PLAYLIST,
};
use crate::queue::MAX_QUEUE_SIZE;
use crate::state::BotData;
use crate::ui::embeds;

fn command_guild(ctx: poise::Context<'_, BotData, BotError>) -> Result<GuildId, BotError> {
    ctx.guild_id()
        .ok_or_else(|| BotError::Voice("this command must be used in a guild".to_owned()))
}

async fn reply_error(
    ctx: poise::Context<'_, BotData, BotError>,
    message: &str,
) -> Result<(), BotError> {
    ctx.send(
        CreateReply::default()
            .ephemeral(true)
            .embed(embeds::error("Playlist", message)),
    )
    .await?;
    Ok(())
}

/// Turn a Lavalink load result into saved tracks, keeping at most `limit`.
///
/// Returns the tracks to save and how many were dropped because of the limit.
pub fn saved_tracks_from_loaded(loaded: LoadedTracks, limit: usize) -> (Vec<SavedTrack>, usize) {
    let tracks = match loaded {
        LoadedTracks::Single(track) | LoadedTracks::SearchResult(track) => vec![track],
        LoadedTracks::Playlist { tracks, .. } => tracks,
        LoadedTracks::Empty => Vec::new(),
    };
    let saved = tracks
        .iter()
        .take(limit)
        .map(SavedTrack::from_track)
        .collect::<Vec<_>>();
    let dropped = tracks.len().saturating_sub(saved.len());
    (saved, dropped)
}

/// Encode one string as a JSON string literal.
fn json_string(value: &str) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| "\"\"".to_owned())
}

/// Export a playlist as the stable JSON document sent by `/playlist export`.
///
/// The shape is `{ "version": 1, "name": ..., "tracks": [{ "title", "author", "uri" }] }`
/// with one track object per line so exported files stay readable.
pub fn export_json(name: &str, tracks: &[SavedTrack]) -> String {
    let lines = tracks
        .iter()
        .map(|track| {
            format!(
                "    {{ \"title\": {}, \"author\": {}, \"uri\": {} }}",
                json_string(&track.title),
                json_string(&track.author),
                json_string(&track.uri),
            )
        })
        .collect::<Vec<_>>();
    let tracks_json = if lines.is_empty() {
        String::new()
    } else {
        format!("\n{}\n  ", lines.join(",\n"))
    };
    format!(
        "{{\n  \"version\": 1,\n  \"name\": {},\n  \"tracks\": [{}]\n}}\n",
        json_string(name),
        tracks_json,
    )
}

/// Guarda y reproduce tus playlists.
#[poise::command(
    slash_command,
    guild_only,
    subcommands("save", "load", "list", "delete", "import", "export")
)]
pub async fn playlist(_ctx: poise::Context<'_, BotData, BotError>) -> Result<(), BotError> {
    Ok(())
}

/// Guarda la pista actual y la cola como una playlist.
#[poise::command(slash_command, guild_only)]
pub async fn save(
    ctx: poise::Context<'_, BotData, BotError>,
    #[description = "Nombre de la playlist"] name: String,
) -> Result<(), BotError> {
    let guild_id = command_guild(ctx)?;
    let locale = crate::commands::guild_locale(ctx.data(), Some(guild_id));
    let name = match normalize_name(&name) {
        Ok(name) => name,
        Err(error) => return reply_error(ctx, error.user_message_for(locale)).await,
    };
    let data = ctx.data();
    let player_ctx = crate::playback::ops::require_player(data, guild_id)?;
    let lock = data.guild_lock(guild_id).await;
    let _guard = lock.lock().await;
    let player = player_ctx
        .get_player()
        .await
        .map_err(|error| BotError::Lavalink(error.to_string()))?;

    let mut tracks = Vec::new();
    if let Some(track) = player.track.as_ref() {
        tracks.push(SavedTrack::from_track(track));
    }
    let mut queued = player_ctx
        .get_queue()
        .get_queue()
        .await
        .map_err(|error| BotError::Lavalink(error.to_string()))?;
    // Loop modes inject internal copies; save only the user's real queue.
    crate::audio::looping::strip_loop_markers(&mut queued);
    tracks.extend(
        queued
            .iter()
            .map(|item| SavedTrack::from_track(&item.track)),
    );
    drop(_guard);

    match data.playlists.save(ctx.author().id.get(), &name, tracks) {
        Ok(count) => {
            ctx.send(CreateReply::default().embed(embeds::success(
                "Playlist guardada",
                format!("**{name}**: {count} pistas."),
            )))
            .await?;
        }
        Err(SaveError::Rejected(error)) => {
            return reply_error(ctx, error.user_message_for(locale)).await
        }
        Err(SaveError::Io(error)) => {
            tracing::warn!(error = %error, "failed to persist playlist");
            return reply_error(ctx, "No se pudo guardar la playlist. Inténtalo de nuevo.").await;
        }
    }
    Ok(())
}

/// Añade una playlist guardada a la cola.
#[poise::command(slash_command, guild_only)]
pub async fn load(
    ctx: poise::Context<'_, BotData, BotError>,
    #[description = "Nombre de la playlist"] name: String,
) -> Result<(), BotError> {
    let guild_id = command_guild(ctx)?;
    let locale = crate::commands::guild_locale(ctx.data(), Some(guild_id));
    let channel_id = current_voice_channel(ctx.cache(), guild_id, ctx.author().id)
        .ok_or(BotError::NotInVoice)?;
    if !channel_is_cached(ctx.cache(), guild_id, channel_id) {
        return Err(BotError::Voice("voice channel is not available".to_owned()));
    }
    let name = match normalize_name(&name) {
        Ok(name) => name,
        Err(error) => return reply_error(ctx, error.user_message_for(locale)).await,
    };
    let data = ctx.data();
    let Some(playlist) = data.playlists.get(ctx.author().id.get(), &name) else {
        return reply_error(ctx, "No existe una playlist con ese nombre.").await;
    };
    ctx.defer().await?;

    let lock = data.guild_lock(guild_id).await;
    let _guard = lock.lock().await;
    let player_ctx =
        ensure_player_context(ctx.serenity_context(), data, guild_id, channel_id).await?;
    let queue_ref = player_ctx.get_queue();
    let total = playlist.tracks.len();
    let mut added = 0usize;
    let mut skipped = 0usize;
    for saved in playlist.tracks {
        let count = queue_ref
            .get_count()
            .await
            .map_err(|error| BotError::Lavalink(error.to_string()))?;
        if count >= MAX_QUEUE_SIZE {
            break;
        }
        let Ok(query) = classify(&saved.uri) else {
            skipped += 1;
            continue;
        };
        let track = match load_tracks(&data.lavalink, guild_id.get(), &query).await {
            Ok(LoadedTracks::Single(track) | LoadedTracks::SearchResult(track)) => track,
            Ok(_) => {
                skipped += 1;
                continue;
            }
            Err(error) => {
                tracing::warn!(uri = %saved.uri, error = %error, "failed to resolve saved track");
                skipped += 1;
                continue;
            }
        };
        let mut track = track;
        track.user_data = Some(serde_json::json!({
            "requester": ctx.author().name,
            "requester_id": ctx.author().id.get().to_string(),
        }));
        if queue_ref.push_to_back(track).is_ok() {
            added += 1;
        }
    }

    let player = player_ctx
        .get_player()
        .await
        .map_err(|error| BotError::Lavalink(error.to_string()))?;
    if player.track.is_none() {
        let _ = player_ctx.skip();
    }
    drop(_guard);

    let description = if skipped > 0 {
        format!(
            "Se añadieron **{added}** de {total} pistas de **{name}** ({skipped} no se pudieron resolver)."
        )
    } else {
        format!("Se añadieron **{added}** de {total} pistas de **{name}**.")
    };
    ctx.send(CreateReply::default().embed(embeds::success("Playlist cargada", description)))
        .await?;
    Ok(())
}

/// Muestra tus playlists guardadas.
#[poise::command(slash_command, guild_only)]
pub async fn list(ctx: poise::Context<'_, BotData, BotError>) -> Result<(), BotError> {
    let names = ctx.data().playlists.list(ctx.author().id.get());
    let description = if names.is_empty() {
        "No tienes playlists guardadas.".to_owned()
    } else {
        names
            .iter()
            .map(|name| format!("• {name}"))
            .collect::<Vec<_>>()
            .join("\n")
    };
    ctx.send(CreateReply::default().embed(embeds::info("Tus playlists", description)))
        .await?;
    Ok(())
}

/// Elimina una playlist guardada.
#[poise::command(slash_command, guild_only)]
pub async fn delete(
    ctx: poise::Context<'_, BotData, BotError>,
    #[description = "Nombre de la playlist"] name: String,
) -> Result<(), BotError> {
    let locale = crate::commands::guild_locale(ctx.data(), ctx.guild_id());
    let name = match normalize_name(&name) {
        Ok(name) => name,
        Err(error) => return reply_error(ctx, error.user_message_for(locale)).await,
    };
    match ctx.data().playlists.delete(ctx.author().id.get(), &name) {
        Ok(true) => {
            ctx.send(CreateReply::default().embed(embeds::success(
                "Playlist eliminada",
                format!("Se eliminó **{name}**."),
            )))
            .await?;
        }
        Ok(false) => return reply_error(ctx, "No existe una playlist con ese nombre.").await,
        Err(error) => {
            tracing::warn!(error = %error, "failed to persist playlist deletion");
            return reply_error(ctx, "No se pudo eliminar la playlist. Inténtalo de nuevo.").await;
        }
    }
    Ok(())
}

/// Importa una playlist o pista desde una URL.
#[poise::command(slash_command, guild_only)]
pub async fn import(
    ctx: poise::Context<'_, BotData, BotError>,
    #[description = "URL de la playlist o pista"] url: String,
    #[description = "Nombre para guardarla (opcional)"] name: Option<String>,
) -> Result<(), BotError> {
    let guild_id = command_guild(ctx)?;
    let locale = crate::commands::guild_locale(ctx.data(), Some(guild_id));
    let query = match classify(&url) {
        Ok(query) => query,
        Err(_) => {
            return reply_error(
                ctx,
                "El enlace no es válido. Pega una URL de playlist o pista.",
            )
            .await
        }
    };
    ctx.defer().await?;
    let data = ctx.data();
    let loaded = match load_tracks(&data.lavalink, guild_id.get(), &query).await {
        Ok(loaded) => loaded,
        Err(error) => {
            tracing::warn!(url = %url, error = %error, "failed to load playlist import");
            return reply_error(ctx, "No se pudo cargar esa URL. Inténtalo de nuevo.").await;
        }
    };
    let meta_name = match &loaded {
        LoadedTracks::Playlist { meta, .. } => Some(meta.name.clone()),
        _ => None,
    };
    let candidate = name.as_deref().or(meta_name.as_deref()).unwrap_or_default();
    let name = match normalize_name(candidate) {
        Ok(name) => name,
        Err(PlaylistError::EmptyName) => "importada".to_owned(),
        Err(error) => return reply_error(ctx, error.user_message_for(locale)).await,
    };
    let (tracks, dropped) = saved_tracks_from_loaded(loaded, MAX_TRACKS_PER_PLAYLIST);
    if tracks.is_empty() {
        return reply_error(ctx, "No se encontró nada en esa URL.").await;
    }
    match data.playlists.save(ctx.author().id.get(), &name, tracks) {
        Ok(count) => {
            let dropped_label = if dropped == 1 {
                "1 omitida".to_owned()
            } else {
                format!("{dropped} omitidas")
            };
            let count_label = if count == 1 {
                "1 pista".to_owned()
            } else {
                format!("{count} pistas")
            };
            let description = if dropped > 0 {
                format!(
                    "**{name}**: se guardaron {count_label} ({dropped_label} por el límite de {MAX_TRACKS_PER_PLAYLIST})."
                )
            } else {
                format!("**{name}**: {count_label}.")
            };
            ctx.send(
                CreateReply::default().embed(embeds::success("Playlist importada", description)),
            )
            .await?;
        }
        Err(SaveError::Rejected(error)) => {
            return reply_error(ctx, error.user_message_for(locale)).await
        }
        Err(SaveError::Io(error)) => {
            tracing::warn!(error = %error, "failed to persist imported playlist");
            return reply_error(ctx, "No se pudo guardar la playlist. Inténtalo de nuevo.").await;
        }
    }
    Ok(())
}

/// Safe attachment file stem: ASCII letters, digits, space, `_` and `-`.
///
/// Playlist names may contain `/`, `\\`, `..` or quotes, which are invalid or
/// dangerous in a file name; anything else becomes `_`, and a stem that ends
/// up empty or dotted falls back to `playlist`.
fn attachment_stem(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, ' ' | '_' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let cleaned = cleaned
        .trim_matches(|c: char| matches!(c, ' ' | '.' | '_'))
        .to_owned();
    if cleaned.is_empty() {
        "playlist".to_owned()
    } else {
        cleaned
    }
}

/// Descarga una playlist guardada como archivo JSON.
#[poise::command(slash_command, guild_only)]
pub async fn export(
    ctx: poise::Context<'_, BotData, BotError>,
    #[description = "Nombre de la playlist"] name: String,
) -> Result<(), BotError> {
    let locale = crate::commands::guild_locale(ctx.data(), ctx.guild_id());
    let name = match normalize_name(&name) {
        Ok(name) => name,
        Err(error) => return reply_error(ctx, error.user_message_for(locale)).await,
    };
    let Some(playlist) = ctx.data().playlists.get(ctx.author().id.get(), &name) else {
        return reply_error(ctx, "No existe una playlist con ese nombre.").await;
    };
    let json = export_json(&name, &playlist.tracks);
    let tracks = playlist.tracks.len();
    let tracks_label = if tracks == 1 {
        "1 pista".to_owned()
    } else {
        format!("{tracks} pistas")
    };
    ctx.send(
        CreateReply::default()
            .ephemeral(true)
            .content(format!("Aquí tienes **{name}** ({tracks_label}) en JSON."))
            .attachment(CreateAttachment::bytes(
                json.into_bytes(),
                format!("{}.json", attachment_stem(&name)),
            )),
    )
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{attachment_stem, export_json, saved_tracks_from_loaded};
    use crate::audio::loader::{LoadedTracks, PlaylistMeta};
    use crate::playlists::SavedTrack;
    use lavalink_rs::model::track::{TrackData, TrackInfo};

    fn track(title: &str, author: &str, uri: Option<&str>) -> TrackData {
        TrackData {
            info: TrackInfo {
                title: title.to_owned(),
                author: author.to_owned(),
                uri: uri.map(str::to_owned),
                ..TrackInfo::default()
            },
            ..TrackData::default()
        }
    }

    fn saved(title: &str, author: &str, uri: &str) -> SavedTrack {
        SavedTrack {
            title: title.to_owned(),
            author: author.to_owned(),
            uri: uri.to_owned(),
        }
    }

    #[test]
    fn sanitizes_attachment_names() {
        assert_eq!(attachment_stem("mi lista"), "mi lista");
        assert_eq!(attachment_stem("a/b"), "a_b");
        assert_eq!(attachment_stem("../x"), "x");
        assert_eq!(attachment_stem(".."), "playlist");
        assert_eq!(attachment_stem("   "), "playlist");
        assert_eq!(attachment_stem("rock & roll!"), "rock _ roll");
    }

    #[test]
    fn imports_a_single_track() {
        let (tracks, dropped) = saved_tracks_from_loaded(
            LoadedTracks::Single(track("Song", "Artist", Some("https://example.com/song"))),
            25,
        );
        assert_eq!(
            tracks,
            vec![saved("Song", "Artist", "https://example.com/song")]
        );
        assert_eq!(dropped, 0);
    }

    #[test]
    fn imports_a_search_result_as_one_track() {
        // A search result has no URI, so the saved track keeps a search term.
        let (tracks, dropped) = saved_tracks_from_loaded(
            LoadedTracks::SearchResult(track("Song", "Artist", None)),
            25,
        );
        assert_eq!(tracks, vec![saved("Song", "Artist", "Artist - Song")]);
        assert_eq!(dropped, 0);
    }

    #[test]
    fn imports_every_playlist_track() {
        let loaded = LoadedTracks::Playlist {
            meta: PlaylistMeta {
                name: "Mix".to_owned(),
                selected_track: None,
            },
            tracks: vec![
                track("One", "Artist", Some("https://example.com/1")),
                track("Two", "Artist", Some("https://example.com/2")),
            ],
        };
        let (tracks, dropped) = saved_tracks_from_loaded(loaded, 25);
        assert_eq!(tracks.len(), 2);
        assert_eq!(tracks[1].title, "Two");
        assert_eq!(dropped, 0);
    }

    #[test]
    fn truncates_to_the_limit() {
        let loaded = LoadedTracks::Playlist {
            meta: PlaylistMeta {
                name: "Mix".to_owned(),
                selected_track: None,
            },
            tracks: (0..5)
                .map(|index| track(&format!("Song {index}"), "Artist", None))
                .collect(),
        };
        let (tracks, dropped) = saved_tracks_from_loaded(loaded, 3);
        assert_eq!(tracks.len(), 3);
        assert_eq!(tracks[2].title, "Song 2");
        assert_eq!(dropped, 2);
    }

    #[test]
    fn imports_nothing_from_an_empty_result() {
        let (tracks, dropped) = saved_tracks_from_loaded(LoadedTracks::Empty, 25);
        assert!(tracks.is_empty());
        assert_eq!(dropped, 0);
    }

    #[test]
    fn exports_stable_json_fields_and_order() {
        let tracks = vec![saved("T", "A", "u"), saved("T2", "A2", "u2")];
        let expected = concat!(
            "{\n",
            "  \"version\": 1,\n",
            "  \"name\": \"mix\",\n",
            "  \"tracks\": [\n",
            "    { \"title\": \"T\", \"author\": \"A\", \"uri\": \"u\" },\n",
            "    { \"title\": \"T2\", \"author\": \"A2\", \"uri\": \"u2\" }\n",
            "  ]\n",
            "}\n",
        );
        assert_eq!(export_json("mix", &tracks), expected);
        let parsed: serde_json::Value = serde_json::from_str(expected).unwrap();
        assert_eq!(parsed["version"], 1);
        assert_eq!(parsed["tracks"][0]["title"], "T");
        assert_eq!(parsed["tracks"][1]["uri"], "u2");
    }

    #[test]
    fn exports_an_empty_playlist() {
        assert_eq!(
            export_json("vacía", &[]),
            "{\n  \"version\": 1,\n  \"name\": \"vacía\",\n  \"tracks\": []\n}\n"
        );
    }

    #[test]
    fn escapes_names_and_track_fields() {
        let json = export_json(
            "mi \"mix\"\\final",
            &[saved(
                "línea\nnueva",
                "Artista",
                "https://example.com/a?b=1&c=2",
            )],
        );
        let parsed: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed["name"], "mi \"mix\"\\final");
        assert_eq!(parsed["tracks"][0]["title"], "línea\nnueva");
        assert_eq!(parsed["tracks"][0]["uri"], "https://example.com/a?b=1&c=2");
        assert!(json.contains("\\\"mix\\\""));
    }
}
