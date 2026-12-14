<div align="center">

<img src="assets/logo.svg" width="160" alt="Discord Bot" />

# Discord Bot

**Discord Bot** de música — Rust, Lavalink v4, API y Studio de escritorio.

[![Release](https://img.shields.io/github/v/release/CGLexe/discordbot?style=flat-square)](https://github.com/CGLexe/discordbot/releases/latest)
[![CI](https://img.shields.io/github/actions/workflow/status/CGLexe/discordbot/ci.yml?branch=main&label=ci&style=flat-square)](https://github.com/CGLexe/discordbot/actions/workflows/ci.yml)
[![Rust 1.100.0](https://img.shields.io/badge/rust-1.100.0-orange?style=flat-square&logo=rust)](rust-toolchain.toml)
[![Licencia](https://img.shields.io/github/license/CGLexe/discordbot?style=flat-square)](LICENSE)
[![GHCR](https://img.shields.io/badge/ghcr.io-cglexe--discordbot-blue?style=flat-square&logo=docker)](https://github.com/CGLexe/discordbot/pkgs/container/discordbot)

[Características](#características) · [Arquitectura](#arquitectura) · [Arranque rápido](#arranque-rápido) · [Comandos](#comandos) · [API y Studio](#api-y-studio) · [Interfaz](#interfaz) · [Configuración](#configuración) · [Despliegue](#despliegue) · [Desarrollo](#desarrollo-y-verificación) · [Documentación](#documentación)

</div>

## Qué es Discord Bot

Discord Bot es un bot de música para Discord escrito en Rust sobre **Lavalink v4**. Su propio proceso hace poco: recibe comandos slash, sigue el estado de voz y reenvía la reproducción al nodo de audio. No hay subproceso de `yt-dlp`, ni codificador de Opus, ni pipeline de audio dentro del bot: decodificar y emitir es trabajo de Lavalink.

Es **un solo núcleo con tres caras**: el bot de Discord, una API HTTP/WS autenticada y **Studio**, la app de escritorio Tauri 2 que lo controla.

El estado de reproducción es por servidor: contexto de reproductor de Lavalink, cola acotada, modos de repetición, filtros, autoplay y temporizador de inactividad con `/247`. La pista actual y la cola se guardan en cada inicio de pista y `/join` las restaura tras un reinicio.

Sin anuncios ni telemetría: el bot habla con Discord y con Lavalink, nada más.

## Características

- **34 comandos slash**, en español por defecto y con catálogo inglés por servidor (`/settings language en`).
- **Lavalink v4 como único motor de audio**: el bot no ejecuta `yt-dlp` ni codifica Opus.
- **API HTTP/WS de 31 rutas** con token Bearer, sesiones OAuth de Discord, autorización por guild y rol, rate limit y auditoría.
- **Studio de escritorio** (Tauri 2 + Svelte 5) con reproductor, ajustes, historial, playlists, login OAuth y eventos WS con reconexión, en modo local o remoto.
- **Persistencia JSON atómica** en `DISCORD_BOT_DATA_DIR`: ajustes, playlists, sesiones, estadísticas y credenciales de la API.
- **Sesiones restaurables**: `/join` recupera la pista y la cola tras un reinicio.
- **Radios**: 8 emisoras verificadas en Lavalink, ampliables con `DISCORD_BOT_RADIO_EXTRA`.
- **Ecualizador de 15 bandas** y presets de filtro.
- **Letras** desde LRCLIB, sincronizadas con la reproducción cuando existen.
- **Historial, autoplay y cola paginada** con controles por botones.
- **Docker Compose** con Lavalink, `yt-cipher` y los servicios de PO Token.
- **Localización es/en** por servidor, con el español como idioma por defecto.
- **MIT**, sin anuncios ni telemetría.

## Arquitectura

```mermaid
flowchart LR
  subgraph discord["Discord"]
    users["Usuarios<br/>comandos slash"]
    gw["Gateway + REST"]
    voice["Servidores de voz"]
  end
  subgraph bot["Discord Bot (Rust)"]
    core["Comandos · playback · cola<br/>estado por guild"]
    api["API HTTP/WS /api/v1<br/>Bearer · 31 rutas · eventos"]
    api -->|"mismas operaciones<br/>guild_lock"| core
  end
  studio["Studio (Tauri 2)<br/>Svelte 5 · HTTP/WS + OAuth"]
  lav["Lavalink v4<br/>audio · cola real"]
  persist[("DISCORD_BOT_DATA_DIR<br/>JSON atómico")]
  users -->|"slash commands"| core
  core <-->|"gateway events"| gw
  core -->|"REST / WebSocket"| lav
  lav -->|"Opus UDP"| voice
  studio -->|"HTTP + WS"| api
  core -.-> persist
  api -.-> persist
```

El bot es el único proceso que guarda el token de Discord y habla con Lavalink; Studio solo habla con la API. La API reutiliza las operaciones de los comandos bajo el mismo lock por guild, y todo lo persistente pasa por `DISCORD_BOT_DATA_DIR`.

Detalle completo: [docs/arquitectura.md](docs/arquitectura.md).

## Arranque rápido

**Requisitos**

- **Rust 1.100.0**, fijado en `rust-toolchain.toml` (con `rustfmt` y `clippy`), o **Docker Compose v2**.
- Un nodo **Lavalink v4** (Java 21) o el `docker-compose.yml` del repo.
- **Node 22** y npm para compilar Studio.
- Una aplicación de Discord con los scopes `bot` y `applications.commands`, permisos **Connect** y **Speak**, e intents **Guilds** y **Guild Voice States**. No se usan intents privilegiados.

### Opción A: Docker Compose

```sh
git clone https://github.com/CGLexe/discordbot.git
cd discordbot
cp .env.example .env      # Windows: copy .env.example .env
# edita .env: DISCORD_TOKEN y LAVALINK_PASSWORD
docker compose up -d
docker compose logs -f discordbot
```

### Opción B: Lavalink local y el bot desde el código

```sh
cp .env.example .env
docker compose up -d lavalink
cargo run --release --locked
```

Si solo necesitas el nodo de audio, `docker compose up -d lavalink` arranca Lavalink y sus dependencias y publica `127.0.0.1:2333`.

En Windows con toolchain GNU, compila y prueba en release (en debug falla el enlace de `lavalink-rs`). No hay binarios precompilados ni imagen de contenedor publicada: se compila desde este repo.

## Comandos

34 comandos, todos slash y solo en servidores. Las respuestas están en español por defecto, con catálogo inglés por servidor (`/settings language en`).

### Reproducción

| Comando | Qué hace |
|---|---|
| `/play <búsqueda>` | Reproduce una URL o busca en YouTube; encola si ya suena algo |
| `/playnext <búsqueda>` | Encola justo después de la pista actual |
| `/search <búsqueda>` | Elige uno de cinco resultados |
| `/skip` | Salta la pista actual |
| `/voteskip` | Vota para saltar |
| `/replay` | Reinicia la pista actual |
| `/previous` | Reproduce la pista anterior del historial |
| `/stop` | Para y vacía la cola, sin salir de voz |
| `/pause` / `/resume` | Pausa o reanuda |
| `/seek <posición>` | Absoluto (`90`, `01:30`) o relativo (`+15`, `-30`) |
| `/volume <0-150>` | Volumen |
| `/now_playing` | Pista, posición, volumen, loop y filtro, con botones |
| `/loop_mode <modo>` | `off`, `track` o `queue` |
| `/filter <preajuste>` | `bassboost`, `nightcore`, `vaporwave`, `8d`, `karaoke` o `clear` |
| `/eq <banda> <ganancia>` | Ecualizador de 15 bandas |
| `/radio [emisora]` | Sintoniza una radio o lista el catálogo |
| `/autoplay` | Reproduce pistas relacionadas cuando se agota la cola |

### Cola y biblioteca

| Comando | Qué hace |
|---|---|
| `/queue` | Pista actual y primera página de la cola |
| `/queueremove <índice>` | Quita una pista |
| `/queuejump <índice>` | Reproduce una pista de inmediato |
| `/queuemove <de> <a>` | Mueve una pista |
| `/queueclear` | Vacía la cola; la pista actual sigue |
| `/shuffleq` | Aleatoriza las próximas pistas |
| `/history` | Pistas recientes del servidor |
| `/playlist save\|load\|list\|delete\|import\|export` | Guarda, carga, lista, borra, importa por URL o exporta en JSON |

### Voz y utilidades

| Comando | Qué hace |
|---|---|
| `/join` | Entra a tu canal de voz y restaura la sesión si la cola está vacía |
| `/leave` | Sale de voz y vacía la cola |
| `/247` | Modo 24/7, sin salida automática |
| `/ping` | Latencia del gateway y HTTP |
| `/lyrics [búsqueda]` | Letra de la pista actual o de una búsqueda; sigue la reproducción si está sincronizada |
| `/settings` | Rol DJ e idioma del servidor |
| `/stats [usuario]` | Estadísticas de escucha |
| `/help` | Todos los comandos por categoría |

## API y Studio

La API vive en `src/api/` y expone **31 rutas** bajo `/api/v1`. Todas exigen `Authorization: Bearer <token>` salvo `POST /api/v1/auth/discord`, la puerta del login OAuth de Discord. El token del dueño sale de `API_TOKEN` o de `data/api_token`; las sesiones OAuth duran 12 horas y se autorizan por guild y rol. Los errores son `application/problem+json` con un `code` estable.

| Área | Rutas | Ejemplos |
|---|---:|---|
| Servicio | 3 | `GET /status`, `GET /health`, `GET /guilds` |
| Reproductor | 8 | `GET /guilds/{id}/player`, `POST .../player/play`, `PUT .../player/volume` |
| Cola | 5 | `GET\|POST /guilds/{id}/queue`, `DELETE .../queue/{index}` |
| Radio | 2 | `GET /radio/stations`, `POST /guilds/{id}/radio` |
| Biblioteca | 8 | ajustes, historial, playlists y estadísticas por usuario |
| Autenticación | 4 | `POST /auth/discord`, `GET /auth/me`, `POST /auth/logout`, `POST /auth/revoke` |
| Eventos | 1 | `WS /events` |

```mermaid
flowchart LR
  req["POST player/play<br/>(misma op. que /play)"] --> lock["guild_lock + permisos"]
  lock --> res["Resuelve la query<br/>en Lavalink"]
  res --> queue["Reproduce o encola<br/>cola real en Lavalink"]
  queue --> ev["Evento de Lavalink"]
  ev --> ws["WS /api/v1/events<br/>snapshot si cambió"]
  ws --> ui["Studio actualiza la UI"]
```

Discord Bot Studio es la app de escritorio (Tauri 2 + Svelte 5): se conecta a la API en `http://127.0.0.1:8787` o a una URL remota con TLS, mantiene el token solo en memoria y se suscribe a los eventos del WebSocket. Desarrollo y comandos en [studio/README.md](studio/README.md).

## Interfaz

![Discord Bot Studio: pantalla de conexión](assets/studio-ui.jpg)

Pantalla de conexión de Discord Bot Studio, tal cual se sirve sin el bot conectado; tras conectar aparece el reproductor.

## Configuración

Copia `.env.example` a `.env` (ignorado por git). Los secretos se leen solo en tiempo de ejecución y el `Debug` de la configuración los redacta.

| Variable | Obligatoria | Defecto |
|---|---|---|
| `DISCORD_TOKEN` | Sí | — |
| `LAVALINK_HOST` | No | `127.0.0.1` |
| `LAVALINK_PORT` | No | `2333` |
| `LAVALINK_PASSWORD` | No | `youshallnotpass` |
| `API_ENABLED` | No | `false` (true si hay `API_TOKEN`) |
| `API_TOKEN` | No | generado en `data/api_token` |
| `DISCORD_BOT_DATA_DIR` | No | `data` |
| `DISCORD_BOT_RADIO_EXTRA` | No | vacío |

Fuente completa en [`.env.example`](.env.example) y [docs/operacion.md](docs/operacion.md). Los nombres anteriores `WAVEMELO_DATA_DIR` y `WAVEMELO_RADIO_EXTRA` se siguen aceptando como fallback.

## Despliegue

El repo trae `docker-compose.yml` (bot + Lavalink + sidecars de YouTube) y `deploy/` con `Caddyfile` y `discordbot.service` para el modo remoto. La API se publica solo en loopback (`127.0.0.1:8787`) y Caddy termina TLS delante. Guía completa en [docs/operacion.md](docs/operacion.md).

<details>
<summary>Servicios del stack</summary>

| Servicio | Rol | Expuesto al host |
|---|---|---|
| `yt-cipher` | Descifrado remoto en `:8001` | No |
| `yt-potoken` | Proveedor de PO Token en `:4416` | No |
| `pot-init` | Renderiza la configuración una vez | No |
| `pot-refresh` | Renueva el PO Token periódicamente | No |
| `lavalink` | Nodo de audio, health check TCP en `:2333` | `127.0.0.1:2333` |
| `bot` | Esta aplicación | API solo en loopback: `127.0.0.1:8787` |

</details>

## Desarrollo y verificación

```sh
cargo fmt --all -- --check
cargo check --all-targets --locked
cargo clippy --all-targets --locked -- -D warnings
cargo build --release --locked
cargo test --release --locked        # Windows GNU
cargo test --locked                 # Linux/CI
cargo test FILTRO -- --nocapture     # un test suelto
```

Studio: `cd studio && npm test && npm run check && npm run build`; y en `studio/src-tauri`, `cargo test --lib`.

La puesta en marcha, el rendimiento y las prioridades están en [docs/desarrollo.md](docs/desarrollo.md).

### Mapa del repo

Los ficheros de configuración de herramientas quedan en la raíz porque Cargo/rustup/Docker/GitHub los buscan ahí.

| Tema | Dónde está |
|---|---|
| Código | `src/` (bot + API) · `studio/` (app Tauri + Svelte) · manifiestos `Cargo.toml`/`Cargo.lock` · pin `rust-toolchain.toml`, formato `rustfmt.toml`, lint `clippy.toml` |
| Despliegue | `docker-compose.yml` · `deploy/Dockerfile` · `deploy/Caddyfile` y `deploy/discordbot.service` · `deploy/lavalink/application.yml` · `deploy/scripts/` |
| Configuración | `.env.example`, `.gitignore`, `.dockerignore`, `.editorconfig`, `AGENTS.md` |
| Comunidad y portada | `README.md`, `LICENSE`, `CONTRIBUTING.md`, `SECURITY.md`, `CHANGELOG.md`, `assets/` (logo), `docs/` (4 documentos) |

## Documentación

| Documento | Contenido |
|---|---|
| [docs/arquitectura.md](docs/arquitectura.md) | Arquitectura, módulos, API de 31 rutas y ADRs |
| [docs/operacion.md](docs/operacion.md) | Variables de entorno, datos, Lavalink y radio, despliegue y seguridad remota |
| [docs/desarrollo.md](docs/desarrollo.md) | Puesta en marcha, verificación, rendimiento, referencias, DJ/IA, recomendación y prioridades |
| [docs/localizacion.md](docs/localizacion.md) | Cubetas, glosario, cobertura y reglas de traducción |
| [CHANGELOG.md](CHANGELOG.md) | Historial por versión |
| [CONTRIBUTING.md](CONTRIBUTING.md) | Cómo contribuir |
| [SECURITY.md](SECURITY.md) | Política de seguridad y reporte privado |

## Estado y limitaciones

Diciembre 2026: **34 comandos**, **290 tests** en Windows (291 en Unix), **70 tests de frontend** y **31 rutas** de API. Discord Bot Studio está en M2 (reproductor, ajustes, historial y playlists).

| Bloque | Detalle |
|---|---|
| **Funciona hoy** | Bot de Discord con playback, cola, playlists, radio, EQ/filtros, letras y estadísticas. API con rutas REST + eventos WS y auth (Bearer / sesiones OAuth). Studio de escritorio local y remoto (dock, cola, búsqueda, playlists, estadísticas; muestra el nombre visible de Discord en la sesión). Persistencia JSON atómica. Stack Docker Compose (bot + Lavalink + sidecars de YouTube). Despliegue con Caddy/systemd. Interfaz en español, cambiable a inglés con `/settings language`. |
| **Diseñado, no implementado** | DJ con IA (proveedores LLM/TTS) y recomendador por gustos: existen como diseño en [`docs/desarrollo.md`](docs/desarrollo.md), no forman parte del producto actual. |
| **Pendiente técnico** | Migración en despliegues existentes: volumen `discordbot-data`, rutas `/opt/discordbot` y servicio `discordbot.service` (los nombres `WAVEMELO_*` se pueden conservar si se prefiere); el identifier de Tauri pasó a `com.discordbot.studio`, así que las instalaciones de escritorio existentes no verán la clave legada de preferencias (directorio de datos nuevo), asumible porque no hay release publicada de la app. La 0.14.4 inaugura los releases propios de este repo (binarios `discordbot` e imagen `ghcr.io/cglexe/discordbot`). Además siguen pendientes: prueba real en voz, logs de la API, TLS + e2e OAuth y credenciales de Spotify/Deezer. |

## Licencia

MIT. Texto completo en [LICENSE](LICENSE).