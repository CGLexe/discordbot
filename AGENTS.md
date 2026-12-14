# AGENTS.md - Discord Bot (Pulse)

Discord Bot es un bot de música para Discord en Rust sobre Lavalink v4, con una API HTTP/WS y una app de escritorio Tauri (Studio): un solo núcleo. El historial del proyecto se conserva bajo licencia MIT. Rust 1.100.0 está fijado en `rust-toolchain.toml`; el paquete y el binario son `discordbot`.

## Documentación

- [`README.md`](README.md): puerta de entrada.
- [`docs/arquitectura.md`](docs/arquitectura.md): arquitectura, módulos, API y ADRs.
- [`docs/operacion.md`](docs/operacion.md): configuración, despliegue y seguridad remota.
- [`docs/desarrollo.md`](docs/desarrollo.md): verificación, rendimiento, DJ/IA y prioridades.
- [`docs/localizacion.md`](docs/localizacion.md): cubetas, glosario y cobertura.

## Reglas operativas

- Verificar con la secuencia exacta de [`docs/desarrollo.md`](docs/desarrollo.md); en Windows GNU, `cargo test --release --locked`.
- Localización: traducir solo TRANSLATE y UPDATE_TEST; nunca KEEP_VALUE ni KEEP_LOG. Conservar placeholders `{}`, Markdown, UTF-8, emojis y `&'static str`. Detalle en [`docs/localizacion.md`](docs/localizacion.md).
- Nunca imprimir, commitear ni pegar valores de `.env` (tokens, contraseñas, webhooks).
- Sin push, PR ni merge sin confirmación explícita del dueño.
- Un agente no aprueba su propio trabajo; la revisión independiente va después de la verificación.
- No borrar cambios ajenos sin preguntar.
- Si la documentación y el código difieren, mandan el código y `.env.example`.

## Recursos de prueba

- El token y los servidores de Discord de Muse se pueden usar para probar con autorización del dueño (Muse se desconecta mientras tanto). `DISCORD_GUILD_ID` registra comandos al instante.
- YouTube: Discord Bot no usa `YOUTUBE_API_KEY`; el playback lo resuelve `youtube-source` en Lavalink.