# Arquitectura

> Retrato real del código (diciembre 2026): Discord Bot en Rust, su API HTTP/WS y Discord Bot Studio en Tauri 2 + Svelte. Aquí se describe lo que hay; las decisiones y sus alternativas están en la tabla de ADR al final.

## Vista general

```
┌──────────────────────────────┐
│ Studio (Tauri 2)             │
│  Svelte 5 + TypeScript       │
│  ┌────────────────────────┐  │
│  │ UI: reproductor, cola, │  │
│  │ radios, ajustes,       │  │
│  │ historial, playlists   │  │
│  └───────────┬────────────┘  │
│              │ IPC (comandos y eventos)
│  ┌───────────▼────────────┐  │
│  │ Rust de la app:        │  │
│  │ HTTP + WS + OAuth      │  │
│  └───────────┬────────────┘  │
└──────────────┼───────────────┘
               │ HTTP + WebSocket (Bearer)
┌──────────────▼───────────────┐
│ Discord Bot (Rust)           │
│  gateway Serenity/Poise      │
│  API Axum en hilo propio     │
│  núcleo: comandos y estado   │
└──────┬───────────────┬───────┘
       │               │
┌──────▼──────┐  ┌─────▼──────────────┐
│ Lavalink v4 │  │ Discord            │
│ voz y audio │  │ gateway + REST     │
└─────────────┘  └────────────────────┘
```

La app nunca habla con Discord ni con Lavalink: habla con la API del bot. El bot es el único que tiene el token de Discord y la conexión al nodo de audio.

## Procesos y runtimes

| Proceso | Runtime | Qué hace |
|---|---|---|
| `discordbot` (binario) | Tokio `current_thread` | Gateway de Discord, comandos y audio |
| Servidor de la API | Hilo propio con Tokio multi-hilo | Sirve `/api/v1/*`; se apaga con el bot |
| Studio | Tauri 2 (webview + Rust) | Interfaz y puente HTTP/WS |

- `src/main.rs` carga la configuración, inicializa los logs, construye el cliente del bot y arranca la API si `api_enabled`; después corre el gateway y la señal de apagado en un `tokio::select!`.
- Al salir se apagan la API y los shards en orden: `api.shutdown()` y `shard_manager.shutdown_all()`.
- La API corre en su propio hilo para no competir con el gateway monohilo (ADR-010). Cada petición lee el estado a través de `PlayerControl`, que toma el lock por guild.
- Studio no guarda el token en disco: se introduce en el formulario y vive en memoria; el llavero del sistema está previsto.

## Módulos del bot (`src/`)

El crate es binario + librería (`src/main.rs` + `src/lib.rs`); los 21 módulos son `pub`, así que el bot puede incrustarse en otro backend.

| Módulo | Responsabilidad |
|---|---|
| `api/` | API HTTP/WS autenticada: router, rutas, acceso, sesiones, límites, eventos y alertas |
| `audio/` | Cliente Lavalink, eventos, carga de pistas, autoplay, idle, filtros, ecualizador, loop, letras en vivo, consultas, radio y voz |
| `autocomplete/` | Sugerencias acotadas para comandos slash |
| `bot/` | Cliente Serenity/Poise, handler de eventos y registro de comandos |
| `commands/` | Los 34 comandos slash y el registro de `/help` |
| `config/` | `AppConfig` desde el entorno, con validación y `Debug` redactado |
| `dj/` | Puertas de permiso del rol DJ y de manager |
| `error/` | `BotError`, `Display` interno y `user_message()` |
| `i18n/` | Catálogo tipado `es`/`en` de mensajes |
| `lifecycle/` | Señal de apagado multiplataforma |
| `logging/` | Logs JSON con filtro de entorno |
| `lyrics/` | Letras de LRCLIB: cliente, limpieza de títulos y troceado |
| `playback/` | Operaciones de reproducción, seek y pista anterior |
| `playlists/` | Persistencia JSON de playlists por usuario |
| `queue/` | Aritmética de cola, paginación y shuffle |
| `sessions/` | Snapshots de sesión por guild para restaurar tras un reinicio |
| `settings/` | Persistencia JSON de ajustes por guild |
| `state/` | `BotData`, `GuildSession`, `GuildStateRegistry` y `LoopControl` |
| `stats/` | Estadísticas de escucha persistidas, indexadas por usuario |
| `ui/` | Embeds, vista «ahora suena», controles interactivos y menú de búsqueda |
| `utils/` | Formato de duración y truncado seguro de Unicode |

Puntos clave del estado:

- `BotData` (`src/state.rs`) reúne configuración, cliente Lavalink, letras, locks por guild, registro de sesiones, ajustes, playlists y sesiones.
- `GuildSession`/`GuildState` guardan lo que Lavalink no expone (volumen, filtro, 24/7, autoplay, historial acotado, votos, EQ) y `LoopControl` el modo de repetición.
- `guild_lock` serializa las transiciones por guild: comandos y API pasan por él.

## Capa de API (`src/api/`)

| Archivo | Responsabilidad |
|---|---|
| `mod.rs` | Router de 31 rutas, autenticación Bearer, problem+json y arranque/apagado del servidor |
| `routes.rs` | Handlers de reproductor, cola y radio |
| `library.rs` | Ajustes, historial y playlists |
| `auth.rs` | Login de Discord, identidad, logout y revocación |
| `access.rs` | Autorización por guild y rol para las sesiones |
| `control.rs` | `PlayerControl`: reutiliza las operaciones de los comandos bajo el lock por guild |
| `events.rs` | WebSocket `/api/v1/events`: `hello` y snapshots de reproductor cada 2 s si cambiaron |
| `limits.rs` | Rate limit por IP (300/min) y por portador (120/min) |
| `sessions.rs` | Sesiones opacas de 12 horas en `data/api_sessions.json` |
| `alerts.rs` | Aviso al webhook de Discord en cada transición de Lavalink |

### Autenticación y autorización

- `Authorization: Bearer <token>` en todas las rutas, incluido el upgrade del WebSocket; la única excepción es `POST /api/v1/auth/discord`, que canjea el código OAuth de Discord.
- Token del dueño: `API_TOKEN` o el persistido en `data/api_token`; tiene acceso completo.
- Sesiones OAuth: token opaco de 12 horas, con `username`/`global_name` opcionales en el DTO de sesión (compatibles hacia atrás). Cada sesión solo accede a sus datos de usuario y a las guilds donde la caché de Discord la ve como miembro, con las mismas puertas que los comandos (`is_dj` para reproducción, `is_manager` para ajustes).
- Sin caché de Discord, las rutas de guild responden `503 bot_not_ready`.
- Límites: 120 peticiones/minuto por portador y 300/minuto por IP; `X-Forwarded-For` solo se confía cuando el par es el proxy loopback.

### Las 31 rutas

| Área | # | Método | Ruta | Qué hace |
|---|---|---|---|---|
| Servicio | 1 | GET | `/api/v1/status` | Versión, uptime, guilds y estado de Lavalink |
| | 2 | GET | `/api/v1/health` | `200 ok` o `503 degraded` según Lavalink |
| | 3 | GET | `/api/v1/guilds` | Guilds con cola y reproducción; una sesión solo ve las suyas |
| Reproductor | 4 | GET | `/api/v1/guilds/{id}/player` | Pista, posición, duración, volumen, loop, filtro, pausa y cola |
| | 5 | POST | `/api/v1/guilds/{id}/player/play` | Resuelve `{"query": "..."}` y reproduce o encola |
| | 6 | POST | `/api/v1/guilds/{id}/player/pause` | Pausa |
| | 7 | POST | `/api/v1/guilds/{id}/player/resume` | Reanuda |
| | 8 | POST | `/api/v1/guilds/{id}/player/skip` | Salta |
| | 9 | POST | `/api/v1/guilds/{id}/player/stop` | Detiene y vacía la cola |
| | 10 | POST | `/api/v1/guilds/{id}/player/seek` | `{"position": "90"}`, `"01:30"`, `"+15"` o `"-30"` |
| | 11 | PUT | `/api/v1/guilds/{id}/player/volume` | `{"volume": 0..=150}` |
| Cola | 12 | GET | `/api/v1/guilds/{id}/queue` | Entradas con índice desde 1 |
| | 13 | POST | `/api/v1/guilds/{id}/queue` | Encola `{"query": "..."}` |
| | 14 | DELETE | `/api/v1/guilds/{id}/queue/{index}` | Quita una entrada |
| | 15 | POST | `/api/v1/guilds/{id}/queue/{index}/jump` | Reproduce una entrada |
| | 16 | POST | `/api/v1/guilds/{id}/queue/shuffle` | Baraja; `409 loop_active` con repetición |
| Radio | 17 | GET | `/api/v1/radio/stations` | Catálogo curado y `DISCORD_BOT_RADIO_EXTRA` |
| | 18 | POST | `/api/v1/guilds/{id}/radio` | Sintoniza `{"station": "kexp"}` |
| Biblioteca | 19 | GET | `/api/v1/guilds/{id}/settings` | Ajustes persistidos |
| | 20 | PUT | `/api/v1/guilds/{id}/settings` | Parchea `dj_role`, `volume`, `loop_mode`, `mode_247`, `autoplay` y `locale` |
| | 21 | GET | `/api/v1/guilds/{id}/history` | Pistas recientes, la más nueva primero |
| | 22 | GET | `/api/v1/users/{id}/playlists` | Lista las playlists del usuario |
| | 23 | POST | `/api/v1/users/{id}/playlists` | Guarda la cola de la guild del cuerpo |
| | 24 | GET | `/api/v1/users/{id}/playlists/{name}` | Una playlist con sus pistas |
| | 25 | DELETE | `/api/v1/users/{id}/playlists/{name}` | Borra una playlist |
| | 26 | GET | `/api/v1/users/{id}/stats` | Estadísticas de escucha del usuario |
| Autenticación | 27 | POST | `/api/v1/auth/discord` | Canjea `{code, redirect_uri}`; única ruta sin bearer |
| | 28 | GET | `/api/v1/auth/me` | Identidad del portador |
| | 29 | POST | `/api/v1/auth/logout` | Revoca la sesión del portador |
| | 30 | POST | `/api/v1/auth/revoke` | Revoca todas las sesiones de un usuario (solo dueño) |
| Eventos | 31 | WS | `/api/v1/events` | `hello` y snapshots de reproductor cada 2 s si cambiaron |

`?guild=<id>` es repetible; sin filtro se escuchan todas las guilds con reproductor. Una sesión debe autorizar cada guild que pida. La API nunca se une por sí sola a voz: sin reproductor responde `409 no_player` y remite a `/join`.

### Eventos WebSocket

Reales hoy:

| Evento | Datos |
|---|---|
| `hello` | Versión del bot, una vez al conectar |
| `player` | Snapshot del reproductor (pista, posición, duración, estado, volumen, cola) por guild suscrita, solo si cambió |

Previstos en el diseño original (aún no emitidos): `queue.changed`, `track.started`/`track.ended`, `radio.changed`, `settings.changed`, `dj.said`, `log` y `error`.

### Códigos de error

Los errores son `application/problem+json` con `code` estable y `message`; el 401 añade `WWW-Authenticate: Bearer` y el 429, `Retry-After`.

| HTTP | `code` |
|---|---|
| 400 | `invalid_index`, `invalid_volume`, `invalid_seek`, `invalid_query`, `invalid_station`, `invalid_dj_role`, `invalid_locale`, `invalid_loop_mode`, `invalid_setting`, `invalid_user`, `invalid_guild_id`, `invalid_playlist_name` |
| 401 | `unauthorized`, `oauth_rejected` |
| 403 | `forbidden` |
| 404 | `empty`, `playlist_not_found`, `not_found` |
| 409 | `no_player`, `queue_full`, `loop_active`, `too_many_playlists`, `empty_playlist` |
| 429 | `rate_limited` |
| 500 | `storage_error` |
| 502 | `lavalink_error`, `discord_unavailable` |
| 503 | `oauth_disabled`, `bot_not_ready` |

## Datos y persistencia

- JSON con escritura atómica (temporal + `sync_all` + rename) y ACL restringidas en los archivos con secretos.
- Un archivo ilegible se aparta como `.corrupt-*` y se bloquea la escritura hasta revisarlo: nunca se sobrescribe con el estado por defecto.
- `DISCORD_BOT_DATA_DIR` (por defecto `data`) contiene `settings.json`, `playlists.json`, `sessions.json`, `stats.json`, `api_token` y `api_sessions.json`; el detalle está en [`operacion.md`](operacion.md). Los nombres anteriores `WAVEMELO_*` se siguen aceptando como fallback.
- La cola real vive en Lavalink: el estado local guarda el modo de repetición, el snapshot, el historial acotado (20) y los ajustes.

Modelo de datos previsto para la app (SQLite local como caché, nunca fuente de verdad):

```sql
connections(id, name, base_url, guild_id, created_at);
oauth_accounts(provider, account_id, display_name, expires_at); -- tokens en el llavero
playlist_cache(id, provider, name, track_count, updated_at);
ui_state(key, value);
```

## Studio en el núcleo

- Frontend Svelte 5 + TypeScript + Vite en `studio/src/`; componentes propios en `studio/src/lib/components/` y vistas M2 en `studio/src/lib/views/`.
- Backend Tauri 2 en `studio/src-tauri/src/lib.rs` con seis comandos: `api_status`, `api_guilds`, `api_call`, `api_events_start`, `api_events_stop` y `oauth_login`.
- `api_call` solo acepta rutas `/api/v1/...`: `safe_path` rechaza `..`, barras codificadas, backslashes y caracteres de control.
- CSP estricta en `tauri.conf.json` y permisos mínimos por ventana.
- OAuth de Discord con el navegador del sistema, redirect loopback en `http://127.0.0.1:3117/callback` y `state` aleatorio verificado.

## Stack

En uso hoy:

| Área | Elección |
|---|---|
| Bot | Rust 1.100 + Tokio + Serenity/Poise |
| Audio | Lavalink v4 vía lavalink-rs |
| API | Axum + Tower sobre Tokio |
| WebSocket | `axum::extract::ws` |
| App | Tauri 2 |
| Frontend | Svelte 5 + TypeScript + Vite |
| Persistencia | JSON atómico en el bot |

Diseñado y aún no implementado:

| Área | Elección | Alternativa | Por qué |
|---|---|---|---|
| OpenAPI | `utoipa` | `aide` | Maduro y genera el cliente |
| Tipos compartidos | `openapi-typescript`; `specta` + `tauri-specta` para IPC | Tipos a mano | Sincronía y testabilidad |
| Estado del servidor | TanStack Query | SWR | Caché, invalidación y reintentos |
| Estado de UI | Zustand | Redux | Simple y local |
| Estilos | Tailwind + Radix | CSS modules | Velocidad sin perder control |
| DB de la app | SQLite (`tauri-plugin-sql` o `sqlx`) | JSON | Consultas y migraciones |
| Secretos | `keyring` | `tauri-plugin-stronghold` | Llavero del sistema |
| OAuth de importación | `oauth2` (PKCE) | Manual | Flujo correcto y mantenido |
| Audio local | `rodio` + `symphonia` | libmpv | Rust puro para MP3/FLAC/OGG/WAV |
| Metadata | `lofty` | `id3` | Formatos y tags modernos |
| IA | NVIDIA NIM (compatible con OpenAI) | OpenAI, local | Elección del dueño; API estándar |
| TTS | NVIDIA TTS NIM | Piper/Kokoro local | Calidad y multilingüe |

## Flujos clave

### Conectar

1. La app busca el bot en `http://127.0.0.1:8787` (o la URL configurada).
2. Pide `/api/v1/status`; si responde, pide el token al usuario o lo lee del llavero (hoy, solo del formulario).
3. Guarda la conexión en memoria y abre el WebSocket.

### Reproducir

1. La app manda `POST /api/v1/guilds/{id}/player/play`.
2. El bot valida, encola y llama a la misma operación que `/play`.
3. Lavalink emite el evento; el WebSocket publica el snapshot del reproductor.
4. La app actualiza la UI sin polling (el sondeo de 2 s queda como red de seguridad).

### DJ

1. El bot arma candidatos.
2. El LLM elige y redacta.
3. El TTS genera audio.
4. El clip se sirve por HTTP local y se encola en Lavalink.
5. `dj.said` llegará a la app y al chat. (Diseñado, no implementado.)

## Reglas de integración

- La API usa las mismas operaciones que los comandos (`src/playback/ops.rs`, `src/queue/ops.rs`, `src/audio/`), no una copia.
- Toda mutación de reproducción toma `BotData::guild_lock`.
- No mantener locks `std` a través de `.await`.
- La API nunca serializa `discord_token`, `lavalink_password`, tokens de sesión ni rutas internas.
- Arranque y apagado ordenados junto al gateway.
- El modo incrustado en Tauri es posible por ser librería, pero no es el MVP (ADR-001): la app habla HTTP.

## Decisiones (ADR)

| ID | Decisión | Alternativa descartada | Motivo |
|---|---|---|---|
| ADR-001 | La app es cliente de una API del bot | Incrustar el bot en Tauri desde el día uno | Mantiene el bot independiente y desplegable |
| ADR-002 | API en 127.0.0.1 con token por defecto | Escuchar en 0.0.0.0 sin auth | Seguridad por defecto |
| ADR-003 | OpenAPI como contrato | Tipos escritos a mano | Sincronía y testabilidad |
| ADR-004 | OAuth solo para importar/metadatos | Reproducir Spotify/Deezer | Las plataformas no lo permiten |
| ADR-005 | IA en el bot | IA en la app | Claves y audio en el servidor |
| ADR-006 | SQLite solo en la app | Migrar el bot a SQLite ya | El bot sigue simple |
| ADR-007 | HTTP/WS como frontera estable | IPC de Tauri | Permite bot local o remoto |
| ADR-008 | TTS por HTTP local + fuente `http` de Lavalink | Habilitar `local` | Menos superficie de ataque |
| ADR-009 | Proveedor de IA por trait | Acoplar a NVIDIA | Cambiar de proveedor sin tocar el DJ |
| ADR-010 | Runtime de la API separado del gateway | Cambiar todo el bot a multi-hilo | Menor riesgo de regresión |