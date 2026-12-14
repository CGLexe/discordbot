use discordbot::api;
use discordbot::bot;
use discordbot::config::AppConfig;
use discordbot::error::BotError;

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), BotError> {
    let config = AppConfig::load()?;
    discordbot::logging::init_logging()?;

    tracing::info!(
        lavalink_host = %config.lavalink_host,
        lavalink_port = config.lavalink_port,
        lavalink_secure = config.lavalink_secure,
        "starting Discord Bot with Lavalink backend"
    );

    let (mut client, data) = bot::build_client(&config).await?;
    let shard_manager = client.shard_manager.clone();

    // The API runs on its own OS thread and multi-thread runtime, so it never
    // competes with the single-threaded gateway runtime.
    let api =
        if config.api_enabled {
            Some(api::ApiServer::start(&config, &data).map_err(|error| {
                BotError::Message(format!("API server failed to start: {error}"))
            })?)
        } else {
            None
        };

    tokio::select! {
        result = client.start() => {
            result?;
        }
        _ = discordbot::lifecycle::shutdown_signal() => {
            tracing::info!("shutdown signal received");
        }
    }

    if let Some(api) = api {
        api.shutdown();
    }
    shard_manager.shutdown_all().await;
    Ok(())
}
