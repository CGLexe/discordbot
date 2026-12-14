use std::sync::Arc;

use poise::{FrameworkContext, FrameworkError};
use serenity::all::Interaction;
use serenity::client::FullEvent;
use serenity::gateway::ActivityData;
use serenity::model::gateway::GatewayIntents;
use serenity::model::user::OnlineStatus;

use crate::audio::client::build_lavalink_client;
use crate::audio::events::handle_voice_event;
use crate::config::AppConfig;
use crate::error::BotError;
use crate::state::{BotData, GuildStateRegistry};

/// Build Poise framework options for the bot.
pub fn framework_options() -> poise::FrameworkOptions<BotData, BotError> {
    poise::FrameworkOptions {
        commands: crate::commands::commands(),
        on_error: |error| Box::pin(on_error(error)),
        event_handler: |ctx, event| Box::pin(event_handler(ctx, event)),
        ..Default::default()
    }
}

/// Minimal intents required for slash commands and voice state tracking.
pub fn gateway_intents() -> GatewayIntents {
    GatewayIntents::GUILDS | GatewayIntents::GUILD_VOICE_STATES
}

/// Handle gateway events: log readiness and forward voice events to lavalink-rs.
pub async fn event_handler(
    framework: FrameworkContext<'_, BotData, BotError>,
    event: &FullEvent,
) -> Result<(), BotError> {
    let data = framework.user_data;

    match event {
        FullEvent::Ready { data_about_bot } => {
            framework
                .serenity_context
                .set_presence(Some(ActivityData::listening("/play")), OnlineStatus::Online);

            // Install runtime handles so event handlers and timers can reach the cache.
            let handles = crate::state::RuntimeHandles {
                shard: framework.serenity_context.shard.clone(),
                cache: Arc::clone(&framework.serenity_context.cache),
                guild_ops: Arc::clone(&data.guild_ops),
            };
            data.guild_states.install_handles(handles);

            tracing::info!(
                bot_user = %data_about_bot.user.tag(),
                guild_count = data_about_bot.guilds.len(),
                shard_id = %framework.serenity_context.shard_id,
                "Discord Bot ready"
            );
        }
        FullEvent::VoiceStateUpdate { .. } | FullEvent::VoiceServerUpdate { .. } => {
            handle_voice_event(event, framework.serenity_context, data, framework.bot_id()).await;
        }
        FullEvent::InteractionCreate {
            interaction: Interaction::Component(component),
        } => {
            if let Err(error) =
                crate::ui::controls::handle_component(framework.serenity_context, component, data)
                    .await
            {
                tracing::warn!(error = ?error, "component interaction handler failed");
            }
        }
        _ => {}
    }
    Ok(())
}

/// Log internal failures and reply privately without leaking details.
pub async fn on_error(error: FrameworkError<'_, BotData, BotError>) {
    let context = error.ctx();

    match &error {
        FrameworkError::Command { ctx, error, .. } => {
            tracing::error!(error = ?error, command = %ctx.command().name, "command failed");
        }
        FrameworkError::Setup { error, .. } => {
            tracing::error!(error = ?error, "framework setup failed");
        }
        FrameworkError::EventHandler { error, .. } => {
            tracing::error!(error = ?error, "event handler failed");
        }
        other => {
            tracing::error!(error = ?other, "framework error");
        }
    }

    let Some(ctx) = context else {
        return;
    };

    let locale = crate::commands::guild_locale(ctx.data(), ctx.guild_id());
    let message = match &error {
        FrameworkError::Command { error, .. } => error.user_message_for(locale),
        FrameworkError::GuildOnly { .. } => {
            crate::i18n::error_text(locale, crate::i18n::ErrorKey::NotInGuild)
        }
        FrameworkError::MissingBotPermissions { .. } => {
            crate::i18n::error_text(locale, crate::i18n::ErrorKey::MissingBotPermissions)
        }
        FrameworkError::MissingUserPermissions { .. } => {
            crate::i18n::error_text(locale, crate::i18n::ErrorKey::MissingUserPermissions)
        }
        FrameworkError::ArgumentParse { .. } => {
            crate::i18n::error_text(locale, crate::i18n::ErrorKey::InvalidArguments)
        }
        FrameworkError::CommandPanic { .. } => {
            crate::i18n::error_text(locale, crate::i18n::ErrorKey::Internal)
        }
        _ => crate::i18n::error_text(locale, crate::i18n::ErrorKey::Generic),
    };

    let reply = poise::CreateReply::default()
        .content(message)
        .ephemeral(true);
    if let Err(reply_error) = ctx.send(reply).await {
        tracing::warn!(error = ?reply_error, "failed to send error reply");
    }
}

/// Construct a Serenity client with Poise registered.
///
/// Returns the client together with the shared bot state, so the binary can
/// start auxiliary services (the HTTP API) from the same instances.
pub async fn build_client(config: &AppConfig) -> Result<(serenity::Client, BotData), BotError> {
    // Fetch the bot's user ID via a temporary HTTP client.
    let http = serenity::http::Http::new(&config.discord_token);
    let current_user = http
        .get_current_user()
        .await
        .map_err(|e| BotError::Discord(Box::new(e)))?;
    let user_id = current_user.id.get();

    tracing::info!(user_id = user_id, "fetched bot user ID");

    // Build the Lavalink client with a registry shared by event handlers.
    // Settings are installed first so any session created by events already
    // starts from persisted preferences.
    let guild_states = Arc::new(GuildStateRegistry::default());
    let settings = Arc::new(crate::settings::SettingsStore::load_default());
    guild_states.install_settings(settings.clone());
    let sessions = Arc::new(crate::sessions::SessionsStore::load_default());
    guild_states.install_sessions(sessions.clone());
    let stats = Arc::new(crate::stats::StatsStore::load_default());
    guild_states.install_stats(stats.clone());
    let lavalink = build_lavalink_client(config, user_id, guild_states.clone()).await?;

    let lyrics =
        crate::lyrics::LyricsClient::new().map_err(|error| BotError::Lyrics(error.to_string()))?;

    let data = BotData {
        config: Arc::new(config.clone()),
        lavalink,
        lyrics,
        guild_ops: Arc::new(tokio::sync::Mutex::new(std::collections::HashMap::new())),
        guild_states,
        settings,
        playlists: Arc::new(crate::playlists::PlaylistsStore::load_default()),
        sessions,
        stats,
    };

    let setup_data = data.clone();
    let setup_guild_id = config.discord_guild_id;
    let framework = poise::Framework::builder()
        .options(framework_options())
        .setup(move |ctx, _ready, framework| {
            let data = setup_data.clone();
            let command_count = framework.options().commands.len();
            let command_names = framework
                .options()
                .commands
                .iter()
                .map(|command| command.name.as_ref())
                .collect::<Vec<_>>()
                .join(", ");

            Box::pin(async move {
                if let Some(guild_id) = setup_guild_id {
                    tracing::info!(
                        count = command_count,
                        names = %command_names,
                        guild_id = %guild_id,
                        "registering slash commands in guild"
                    );
                    poise::builtins::register_in_guild(
                        ctx,
                        &framework.options().commands,
                        guild_id,
                    )
                    .await?;
                } else {
                    tracing::info!(
                        count = command_count,
                        names = %command_names,
                        "registering slash commands globally"
                    );
                    poise::builtins::register_globally(ctx, &framework.options().commands).await?;
                }

                tracing::info!(
                    count = command_count,
                    names = %command_names,
                    "slash commands registered"
                );
                Ok(data)
            })
        })
        .build();

    let client =
        serenity::client::ClientBuilder::new(config.discord_token.clone(), gateway_intents())
            .framework(framework)
            .await?;
    Ok((client, data))
}
