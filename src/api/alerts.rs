//! Background health monitoring and Discord webhook alerts (milestone R5).
//!
//! The API cannot report its own death: this task watches the audio layer and
//! posts transitions to an owner-configured webhook. External monitors cover
//! the API side through `GET /api/v1/health`.

use std::sync::Arc;
use std::time::Duration;

use super::AudioProbe;

/// Bound for opening a connection to the webhook.
const ALERT_CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// Bound for one complete webhook request.
const ALERT_REQUEST_TIMEOUT: Duration = Duration::from_secs(10);

/// Where and how often to alert.
#[derive(Debug, Clone)]
pub struct AlertConfig {
    /// Discord webhook URL. Secret: never logged.
    pub webhook: String,
    /// Time between health probes.
    pub interval: Duration,
}

/// Message for a state transition, or `None` when nothing changed.
#[must_use]
pub fn alert_for(previous: Option<bool>, connected: bool) -> Option<&'static str> {
    match previous {
        None if !connected => Some("Discord Bot: Lavalink no responde al arrancar la API."),
        Some(false) if connected => Some("Discord Bot: Lavalink vuelve a estar conectado."),
        Some(true) if !connected => Some("Discord Bot: Lavalink se ha desconectado."),
        _ => None,
    }
}

/// Probe the audio layer forever and post state changes to the webhook.
pub async fn monitor(audio: Arc<dyn AudioProbe>, alerts: AlertConfig) {
    let client = reqwest::Client::builder()
        .connect_timeout(ALERT_CONNECT_TIMEOUT)
        .timeout(ALERT_REQUEST_TIMEOUT)
        .build()
        .unwrap_or_else(|error| {
            tracing::warn!(%error, "failed to build the alert client; using defaults");
            reqwest::Client::new()
        });
    let mut last: Option<bool> = None;
    let mut ticker = tokio::time::interval(alerts.interval);
    loop {
        ticker.tick().await;
        let connected = audio.lavalink_connected();
        if let Some(message) = alert_for(last, connected) {
            if let Err(error) = client
                .post(alerts.webhook.as_str())
                .json(&serde_json::json!({ "content": message }))
                .send()
                .await
            {
                tracing::warn!(error = %error, "failed to send the health alert");
            }
        }
        last = Some(connected);
    }
}

#[cfg(test)]
mod tests {
    use super::alert_for;

    #[test]
    fn alerts_only_on_transitions() {
        assert!(alert_for(None, true).is_none());
        assert!(alert_for(None, false).is_some());
        assert!(alert_for(Some(true), true).is_none());
        assert!(alert_for(Some(true), false).is_some());
        assert!(alert_for(Some(false), false).is_none());
        assert!(alert_for(Some(false), true).is_some());
    }
}
