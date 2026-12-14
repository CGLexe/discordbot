//! Discord Bot Studio: Tauri commands that talk to the Discord Bot API.
//!
//! The webview never holds the bot token beyond the form field: commands take
//! it per call and nothing is persisted.

use std::sync::Mutex;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use reqwest::{Client, Method};
use serde_json::Value;
use tauri::{AppHandle, Emitter, State};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tokio_tungstenite::tungstenite::Message;

/// Normalize a user-supplied base URL: trim spaces and trailing slashes.
fn base_url(input: &str) -> String {
    input.trim().trim_end_matches('/').to_owned()
}

fn client() -> Result<Client, String> {
    Client::builder()
        .timeout(Duration::from_secs(8))
        .build()
        .map_err(|error| error.to_string())
}

async fn get_json(
    client: &Client,
    base_url: &str,
    token: &str,
    path: &str,
) -> Result<Value, String> {
    call(client, base_url, token, Method::GET, path, None).await
}

/// Whether a path is a plain `/api/v1/...` route.
///
/// Dot segments (raw or percent-encoded), backslashes and encoded slashes are
/// rejected because URL parsers normalize them and could escape the prefix.
/// Control characters are rejected too: the URL parser strips tabs and line
/// breaks, so `".\n."` would otherwise become a `..` segment.
fn safe_path(path: &str) -> bool {
    let lowered = path.to_ascii_lowercase();
    path.starts_with("/api/v1/")
        && !path.chars().any(char::is_control)
        && !path.contains('\\')
        && !lowered.contains("..")
        && !lowered.contains("%2e")
        && !lowered.contains("%2f")
        && !lowered.contains("%5c")
}

/// Perform one authenticated request and return its JSON body.
///
/// Only `/api/v1/...` paths are accepted, so the webview cannot use this
/// command to reach anything else on the bot host.
async fn call(
    client: &Client,
    base_url: &str,
    token: &str,
    method: Method,
    path: &str,
    body: Option<Value>,
) -> Result<Value, String> {
    if !safe_path(path) {
        return Err("Ruta no permitida.".to_owned());
    }
    if base_url.is_empty() {
        return Err("La URL del bot está vacía.".to_owned());
    }
    if token.trim().is_empty() {
        return Err("Falta el token de la API.".to_owned());
    }
    let mut request = client
        .request(method, format!("{base_url}{path}"))
        .bearer_auth(token.trim());
    if let Some(body) = body {
        request = request.json(&body);
    }
    let response = request
        .send()
        .await
        .map_err(|error| format!("No se pudo conectar con el bot: {error}"))?;
    let status = response.status().as_u16();
    let text = response
        .text()
        .await
        .map_err(|error| format!("Respuesta ilegible del bot: {error}"))?;
    let value: Value = serde_json::from_str(&text).unwrap_or(Value::String(text));
    if (200..300).contains(&status) {
        Ok(value)
    } else if status == 401 {
        Err("El bot rechazó el token (401).".to_owned())
    } else {
        let message = value
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("El bot rechazó la petición.");
        let code = value.get("code").and_then(Value::as_str).unwrap_or("");
        Err(format!("{message} [{code} {status}]"))
    }
}

/// GET /api/v1/status on the bot.
#[tauri::command]
async fn api_status(base_url: String, token: String) -> Result<Value, String> {
    let client = client()?;
    get_json(
        &client,
        &self::base_url(&base_url),
        &token,
        "/api/v1/status",
    )
    .await
}

/// GET /api/v1/guilds on the bot.
#[tauri::command]
async fn api_guilds(base_url: String, token: String) -> Result<Value, String> {
    let client = client()?;
    get_json(
        &client,
        &self::base_url(&base_url),
        &token,
        "/api/v1/guilds",
    )
    .await
}

/// Authenticated request against the bot API; `method` is GET, POST, PUT or DELETE.
#[tauri::command]
async fn api_call(
    base_url: String,
    token: String,
    method: String,
    path: String,
    body: Option<Value>,
) -> Result<Value, String> {
    let method = match method.as_str() {
        "GET" => Method::GET,
        "POST" => Method::POST,
        "PUT" => Method::PUT,
        "DELETE" => Method::DELETE,
        _ => return Err("Método no soportado.".to_owned()),
    };
    let client = client()?;
    call(
        &client,
        &self::base_url(&base_url),
        &token,
        method,
        &path,
        body,
    )
    .await
}

/// Stop channel for the running events websocket, if any.
#[derive(Default)]
struct EventsHandle(Mutex<Option<tokio::sync::oneshot::Sender<()>>>);

/// Turn an HTTP base URL into the events websocket URL.
fn events_url(base_url: &str, guilds: &[String]) -> Result<String, String> {
    let mut url = if let Some(rest) = base_url.strip_prefix("https://") {
        format!("wss://{rest}")
    } else if let Some(rest) = base_url.strip_prefix("http://") {
        format!("ws://{rest}")
    } else {
        return Err("La URL del bot debe empezar por http:// o https://.".to_owned());
    };
    url.push_str("/api/v1/events");
    let filter: Vec<String> = guilds
        .iter()
        .filter(|guild| guild.chars().all(|c| c.is_ascii_digit()) && !guild.is_empty())
        .map(|guild| format!("guild={guild}"))
        .collect();
    if !filter.is_empty() {
        url.push('?');
        url.push_str(&filter.join("&"));
    }
    Ok(url)
}

/// Open the bot events websocket and forward each message as a `bot-event`.
#[tauri::command]
async fn api_events_start(
    app: AppHandle,
    state: State<'_, EventsHandle>,
    base_url: String,
    token: String,
    guilds: Vec<String>,
) -> Result<(), String> {
    if token.trim().is_empty() {
        return Err("Falta el token de la API.".to_owned());
    }
    if let Some(stop) = state
        .0
        .lock()
        .map_err(|_| "Estado bloqueado.".to_owned())?
        .take()
    {
        let _ = stop.send(());
    }
    let base = self::base_url(&base_url);
    let url = events_url(&base, &guilds)?;
    let mut request = url
        .into_client_request()
        .map_err(|error| format!("URL de eventos inválida: {error}"))?;
    request.headers_mut().insert(
        "Authorization",
        HeaderValue::from_str(&format!("Bearer {}", token.trim()))
            .map_err(|_| "Token inválido.".to_owned())?,
    );
    let (socket, _) = tokio_tungstenite::connect_async(request)
        .await
        .map_err(|error| format!("No se pudo abrir el canal de eventos: {error}"))?;
    let (mut write, mut read) = socket.split();
    let (stop_tx, mut stop_rx) = tokio::sync::oneshot::channel();
    *state.0.lock().map_err(|_| "Estado bloqueado.".to_owned())? = Some(stop_tx);

    tauri::async_runtime::spawn(async move {
        loop {
            tokio::select! {
                _ = &mut stop_rx => {
                    let _ = write.close().await;
                    break;
                }
                message = read.next() => match message {
                    Some(Ok(Message::Text(text))) => {
                        let _ = app.emit("bot-event", text.to_string());
                    }
                    Some(Ok(Message::Close(_)) | Err(_)) | None => break,
                    _ => {}
                },
            }
        }
        let _ = app.emit("bot-events-closed", ());
    });
    Ok(())
}

/// Close the events websocket, if one is open.
// Tauri's command macro requires State by value, even though it is only read.
#[allow(clippy::needless_pass_by_value)]
#[tauri::command]
fn api_events_stop(state: State<'_, EventsHandle>) {
    if let Ok(mut slot) = state.0.lock() {
        if let Some(stop) = slot.take() {
            let _ = stop.send(());
        }
    }
}

/// Loopback port registered as the Discord OAuth redirect.
const OAUTH_PORT: u16 = 3117;

/// Redirect URI that the Discord OAuth app must register.
fn redirect_uri() -> String {
    format!("http://127.0.0.1:{OAUTH_PORT}/callback")
}

/// Percent-encode a query value (RFC 3986 unreserved characters stay).
fn urlencode(value: &str) -> String {
    use std::fmt::Write as _;

    let mut output = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                output.push(char::from(byte));
            }
            _ => {
                let _ = write!(output, "%{byte:02X}");
            }
        }
    }
    output
}

/// Decode a percent-encoded query value.
fn percent_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut output = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'%' if index + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[index + 1..index + 3]).ok();
                if let Some(byte) = hex.and_then(|hex| u8::from_str_radix(hex, 16).ok()) {
                    output.push(byte);
                    index += 3;
                } else {
                    output.push(b'%');
                    index += 1;
                }
            }
            b'+' => {
                output.push(b' ');
                index += 1;
            }
            byte => {
                output.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&output).into_owned()
}

/// Random, unguessable value echoed back by Discord to bind the redirect to
/// this login attempt.
fn oauth_state() -> Result<String, String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes)
        .map_err(|error| format!("No se pudo generar el state de OAuth: {error}"))?;
    Ok(encode_hex(&bytes))
}

/// Lowercase hex encoding used for the OAuth state.
fn encode_hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut output = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(output, "{byte:02x}");
    }
    output
}

/// Discord authorize URL for the identify scope.
fn oauth_url(client_id: &str, state: &str) -> String {
    format!(
        "https://discord.com/oauth2/authorize?client_id={client_id}&response_type=code&redirect_uri={}&scope=identify&state={}",
        urlencode(&redirect_uri()),
        urlencode(state)
    )
}

/// Extract the authorization code from the redirect request line.
///
/// Only a GET to /callback is accepted, and the state must match the value
/// generated for this login: Discord echoes it precisely to reject forged
/// redirects.
fn callback_code(request_line: &str, expected_state: &str) -> Result<String, String> {
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or_default();
    let target = parts
        .next()
        .ok_or_else(|| "Respuesta de Discord inválida.".to_owned())?;
    if method != "GET" || !(target == "/callback" || target.starts_with("/callback?")) {
        return Err("Respuesta de Discord inválida.".to_owned());
    }
    let query = target.split_once('?').map_or("", |(_, query)| query);
    let mut code = None;
    let mut error = None;
    let mut state = None;
    for pair in query.split('&') {
        let Some((key, value)) = pair.split_once('=') else {
            continue;
        };
        match key {
            "code" => code = Some(percent_decode(value)),
            "error" => error = Some(percent_decode(value)),
            "state" => state = Some(percent_decode(value)),
            _ => {}
        }
    }
    if let Some(error) = error {
        return Err(format!("Discord canceló el inicio de sesión ({error})."));
    }
    if state.as_deref() != Some(expected_state) {
        return Err("El state de OAuth no coincide; inicio de sesión cancelado.".to_owned());
    }
    code.filter(|code| !code.is_empty())
        .ok_or_else(|| "Discord no devolvió ningún código.".to_owned())
}

/// Open a URL in the user's default browser.
fn open_browser(url: &str) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    let mut command = {
        let mut command = std::process::Command::new("cmd");
        command.args(["/C", "start", "", url]);
        command
    };
    #[cfg(target_os = "macos")]
    let mut command = {
        let mut command = std::process::Command::new("open");
        command.arg(url);
        command
    };
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut command = {
        let mut command = std::process::Command::new("xdg-open");
        command.arg(url);
        command
    };
    command
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("No se pudo abrir el navegador: {error}"))
}

/// Wait for Discord's redirect on the loopback listener and return the code.
fn wait_for_callback(url: &str, expected_state: &str) -> Result<String, String> {
    let listener = std::net::TcpListener::bind(("127.0.0.1", OAUTH_PORT)).map_err(|error| {
        format!("No se pudo abrir el puerto {OAUTH_PORT} para el inicio de sesión: {error}")
    })?;
    listener
        .set_nonblocking(true)
        .map_err(|error| format!("No se pudo preparar el listener: {error}"))?;
    open_browser(url)?;

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(180);
    loop {
        if std::time::Instant::now() > deadline {
            return Err("El inicio de sesión caducó; inténtalo de nuevo.".to_owned());
        }
        match listener.accept() {
            Ok((mut stream, _)) => {
                stream.set_nonblocking(false).ok();
                stream
                    .set_read_timeout(Some(std::time::Duration::from_secs(5)))
                    .ok();
                let mut buffer = [0u8; 2048];
                let read = std::io::Read::read(&mut stream, &mut buffer).unwrap_or(0);
                let request = String::from_utf8_lossy(&buffer[..read]);
                let result =
                    callback_code(request.lines().next().unwrap_or_default(), expected_state);
                let html = if result.is_ok() {
                    "<!doctype html><meta charset=\"utf-8\"><h1>Sesión iniciada</h1><p>Ya puedes volver a Discord Bot Studio.</p>"
                } else {
                    "<!doctype html><meta charset=\"utf-8\"><h1>No se pudo iniciar sesión</h1><p>Vuelve a Discord Bot Studio e inténtalo de nuevo.</p>"
                };
                let response = format!(
                    "HTTP/1.1 200 OK\\r\\nContent-Type: text/html; charset=utf-8\\r\\nContent-Length: {}\\r\\nConnection: close\\r\\n\\r\\n{html}",
                    html.len()
                );
                let _ = std::io::Write::write_all(&mut stream, response.as_bytes());
                return result;
            }
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            Err(error) => {
                return Err(format!(
                    "No se pudo recibir la respuesta de Discord: {error}"
                ));
            }
        }
    }
}

/// A session returned by the bot after a successful Discord login.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
struct LoginSession {
    token: String,
    user_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    username: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    global_name: Option<String>,
    expires_at: u64,
}

/// Open the Discord login in the browser and exchange the code for a session.
#[tauri::command]
async fn oauth_login(base_url: String, client_id: String) -> Result<LoginSession, String> {
    let client_id = client_id.trim().to_owned();
    if client_id.is_empty()
        || !client_id
            .chars()
            .all(|character| character.is_ascii_digit())
    {
        return Err("El client id de Discord debe ser numérico.".to_owned());
    }
    let base = self::base_url(&base_url);
    let redirect = redirect_uri();
    let state = oauth_state()?;
    let url = oauth_url(&client_id, &state);
    let code = tauri::async_runtime::spawn_blocking(move || wait_for_callback(&url, &state))
        .await
        .map_err(|_| "La espera del inicio de sesión falló.".to_owned())??;

    // The bot may spend two 10-second Discord requests exchanging the code,
    // so this exchange gets a longer bound than the regular API client.
    let http = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(25))
        .build()
        .map_err(|error| format!("No se pudo preparar el cliente de inicio de sesión: {error}"))?;
    let response = http
        .post(format!("{base}/api/v1/auth/discord"))
        .json(&serde_json::json!({ "code": code, "redirect_uri": redirect }))
        .send()
        .await
        .map_err(|error| format!("No se pudo hablar con el bot: {error}"))?;
    let status = response.status();
    if !status.is_success() {
        let body = response.text().await.unwrap_or_default();
        let code = serde_json::from_str::<serde_json::Value>(&body)
            .ok()
            .and_then(|value| {
                value
                    .get("code")
                    .and_then(|code| code.as_str().map(str::to_owned))
            });
        return Err(match code.as_deref() {
            Some("oauth_disabled") => {
                "El bot no tiene configurado el login de Discord (DISCORD_OAUTH_CLIENT_ID/SECRET)."
                    .to_owned()
            }
            Some("oauth_rejected") => {
                "Discord rechazó el inicio de sesión. Inténtalo de nuevo.".to_owned()
            }
            Some(code) => format!("El bot rechazó el inicio de sesión ({code}, HTTP {status})."),
            None => format!("El bot rechazó el inicio de sesión (HTTP {status})."),
        });
    }
    response
        .json::<LoginSession>()
        .await
        .map_err(|_| "El bot devolvió una sesión inválida.".to_owned())
}
/// Start the Studio desktop app.
///
/// # Panics
///
/// Panics when the Tauri runtime cannot be built (for example a missing
/// webview or an invalid configuration).
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .manage(EventsHandle::default())
        .setup(|app| {
            if cfg!(debug_assertions) {
                app.handle().plugin(
                    tauri_plugin_log::Builder::default()
                        .level(log::LevelFilter::Info)
                        .build(),
                )?;
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            api_status,
            api_guilds,
            api_call,
            api_events_start,
            api_events_stop,
            oauth_login
        ])
        .run(tauri::generate_context!())
        .expect("error while building tauri application");
}

#[cfg(test)]
mod tests {
    use super::{base_url, callback_code, events_url, oauth_state, oauth_url, safe_path};

    #[test]
    fn normalizes_the_base_url() {
        assert_eq!(
            base_url(" http://127.0.0.1:8787/ "),
            "http://127.0.0.1:8787"
        );
        assert_eq!(base_url("http://host:1///"), "http://host:1");
        assert_eq!(base_url(""), "");
    }

    #[test]
    fn rejects_paths_that_could_escape_the_api_prefix() {
        assert!(safe_path("/api/v1/status"));
        assert!(safe_path("/api/v1/guilds/42/queue"));
        assert!(!safe_path("/api/v1/../admin"));
        assert!(!safe_path("/api/v1/..\\..\\admin"));
        assert!(!safe_path("/api/v1/%2e%2e/status"));
        assert!(!safe_path("/api/v1/%2Fadmin"));
        assert!(!safe_path("/api/v1/.\n./admin"));
        assert!(!safe_path("/api/v1/.\t./admin"));
        assert!(!safe_path("/api/v1/.\r./admin"));
        assert!(!safe_path("/admin"));
        assert!(!safe_path("http://evil/api/v1/status"));
    }

    #[test]
    fn builds_the_events_url() {
        assert_eq!(
            events_url("http://127.0.0.1:8787", &[]).unwrap(),
            "ws://127.0.0.1:8787/api/v1/events"
        );
        assert_eq!(
            events_url("https://bot.example", &["1".to_owned(), "22".to_owned()]).unwrap(),
            "wss://bot.example/api/v1/events?guild=1&guild=22"
        );
        assert_eq!(
            events_url("http://host", &["bad".to_owned()]).unwrap(),
            "ws://host/api/v1/events"
        );
        assert!(events_url("ftp://host", &[]).is_err());
    }

    #[test]
    fn builds_the_discord_authorize_url() {
        let url = oauth_url("123", "abc123");
        assert!(url.starts_with("https://discord.com/oauth2/authorize?client_id=123&"));
        assert!(url.contains("redirect_uri=http%3A%2F%2F127.0.0.1%3A3117%2Fcallback"));
        assert!(url.contains("scope=identify"));
        assert!(url.contains("state=abc123"));
    }

    #[test]
    fn oauth_state_is_random_hex() {
        let first = oauth_state().expect("state");
        let second = oauth_state().expect("state");
        assert_eq!(first.len(), 32);
        assert!(first.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(first, second);
    }

    #[test]
    fn reads_the_code_from_the_redirect() {
        assert_eq!(
            callback_code("GET /callback?code=abc123&state=s1 HTTP/1.1", "s1").unwrap(),
            "abc123"
        );
        assert_eq!(
            callback_code("GET /callback?code=a%2Fb&state=s1 HTTP/1.1", "s1").unwrap(),
            "a/b"
        );
        assert!(callback_code("GET /callback?error=access_denied HTTP/1.1", "s1").is_err());
        assert!(callback_code("GET /callback HTTP/1.1", "s1").is_err());
        // A forged or missing state is rejected.
        assert!(callback_code("GET /callback?code=abc&state=other HTTP/1.1", "s1").is_err());
        assert!(callback_code("GET /callback?code=abc HTTP/1.1", "s1").is_err());
        // Only GET /callback is a valid redirect.
        assert!(callback_code("POST /callback?code=abc&state=s1 HTTP/1.1", "s1").is_err());
        assert!(callback_code("GET /other?code=abc&state=s1 HTTP/1.1", "s1").is_err());
    }
}
