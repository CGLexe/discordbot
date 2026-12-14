# Desarrollo

> Puesta en marcha, verificación, rendimiento, referencias, diseño del DJ y de la recomendación, prioridades y deuda conocida. Todo lo que aún no existe va marcado como tal.

## Puesta en marcha

1. Instala la toolchain fijada en `rust-toolchain.toml` (Rust 1.100.0 con `rustfmt` y `clippy`); `rustup` la resuelve sola.
2. Copia `.env.example` a `.env` y pon un token de **bot de pruebas**. Nunca commitees `.env`.
3. Levanta un nodo Lavalink v4 si quieres probar reproducción: `docker compose up -d lavalink`.
4. Compila y ejecuta: `cargo run` (o `cargo build --release --locked` y el binario).

Para Studio: Node 22 y npm; `cd studio && npm install && npm run tauri dev`.

## Verificación exacta

Bot:

```sh
cargo fmt --all -- --check
cargo check --all-targets --locked
cargo clippy --all-targets --locked -- -D warnings
cargo build --release --locked
cargo test --release --locked   # Windows GNU: --release es obligatorio; en Linux/CI: cargo test --locked
```

Studio:

```sh
cd studio
npm run check
npm run build
npm test
cd src-tauri && cargo clippy --locked -- -D warnings && cargo test --lib
```

Antes del PR: `cargo fmt --all` y `cargo clippy --all-targets -- -D warnings -W clippy::pedantic`.
Test individual: `cargo test FILTRO -- --nocapture` o `cargo test RUTA::DEL::TEST -- --exact`.

Estado (diciembre 2026): **283 tests** del bot en Windows (284 en Unix), **6** de Studio (Rust) y **66** de frontend, con `clippy -D warnings` en 0.

## Rendimiento

Objetivo: que el bot quepa en una PC que también juega, emula o hace streaming, sin perder calidad de uso.

| Componente | Consumo |
|---|---|
| Bot (`discordbot`) | ~4 MiB RSS |
| Binario release | 9,73 MiB |
| Lavalink + plugins | ~300 MiB |
| `yt-cipher` | ~230 MiB |
| `yt-potoken` | ~110 MiB (134 pico) |
| `pot-refresh` | ~33 MiB |
| `pot-init` | sale a los segundos |

Conclusión: **el bot no es el coste**. El peso está en la JVM de Lavalink y en los sidecars de YouTube.

Lo que ya está bien:

- `[profile.release]` con `opt-level = "z"`, `lto = "thin"`, `codegen-units = 1` y `strip = "symbols"`.
- Estructuras acotadas: cola de 200, caché de 200, recientes 20, votos de skip acotados.
- Las sesiones y los locks por guild se eliminan al salir, así que no crecen sin límite.
- Las letras se piden solo al usar el comando y se trocean con límites de Discord.

Plan de optimización:

- **Operativo**: ajustar el heap de Lavalink (128 MB para 1-10 reproductores, 256 MB para 10-50, 512 MB para 50-200, G1GC); no levantar los sidecars de YouTube si no se usan (~340 MiB); compartir un Lavalink entre instancias; separar Lavalink y bot por máquina.
- **Código (medir antes de tocar)**: comparar `opt-level = "s"` con `"z"`, añadir un `/stats` de dueño (guilds, reproductores, cola media, RSS), evaluar `panic = "abort"`, instrumentar letras y timers, y pasar a SQLite si el perfil de gustos crece.
- **Medición**: RSS con `Get-Process` o `ps` en sesión real, `cargo bloat` para el binario y benchmarks de cola si hay regresión.

Regla: no cambiar la experiencia de uso por micro-optimizaciones. Primero medir, luego tocar, y cada cambio con su test.

## Referencias

Proyectos que valen la pena estudiar, no solo los más populares.

| Proyecto | Por qué mirarlo |
|---|---|
| [Jockie Music](https://www.jockiemusic.com/commands) | Arquitectura multi-bot, permisos por comando y catálogo enorme |
| [Beatra](https://beatra.app/) | Reproductor web, juegos en voz y «taste match» |
| [eara](https://eara.io/) | Integración con Discord Activities y letras sincronizadas |
| [Muse](https://github.com/museofficial/muse) | Caché local y conversión de fuentes (es el bot que usa el dueño) |
| [Lyra](https://github.com/lyra-music/lyra) | Bot self-hostable en Rust; reparto justo de la cola |
| [BeatBot](https://github.com/OnBeat-Project/beatbot) | Estructura de un bot Rust open source |
| [Boombox](https://github.com/Boombox-Discord/Boombox) | Organización de comandos y Docker con Lavalink |
| [JMusicBot](https://github.com/jagrosh/MusicBot) | Configuración y UX clásica |
| [Red-DiscordBot](https://github.com/Cog-Creators/Red-DiscordBot) | Modularidad y permisos |
| [Lavalink](https://lavalink.dev/) | El nodo de audio; tuning de heap y plugins |
| [LavaSrc](https://github.com/topi314/LavaSrc) | Spotify, Apple Music, Deezer, Tidal… |
| [youtube-source](https://github.com/lavalink-devs/youtube-source) | Clientes de YouTube, PO Token y cipher |
| [yt-cipher](https://github.com/kikkia/yt-cipher) | Descifrado de firma y `n` |
| [bgutil-ytdlp-pot-provider](https://github.com/Brainicism/bgutil-ytdlp-pot-provider) | PO Token sin cuenta de Google |
| [SponsorBlock plugin](https://github.com/topi314/SponsorBlock) | Saltar patrocinios desde Lavalink |
| [Tauri 2](https://tauri.app/) | Shell de escritorio Rust + webview |
| [RustMusic](https://github.com/LingyunStudio/RustMusic) | Tauri 2, biblioteca local, EQ y bajo consumo |
| [viboplr](https://github.com/outcast1000/viboplr) | Arquitectura por plugins, radios y letras |
| [LunoRX desktop](https://github.com/LunoRX-RS/desktop) | Núcleo Rust + libmpv para YouTube Music |
| [rustmusic-desktop](https://github.com/larevuegeek/rustmusic-desktop) | Hi-Res, WASAPI exclusivo y letras |
| [NVIDIA NIM](https://build.nvidia.com/) | LLM, TTS (Magpie) y ASR con API compatible con OpenAI |
| [Clabbe](https://github.com/AlexGustafsson/clabbe) | Bot de música self-hosted con capa de IA |
| [PipSqueekBot](https://github.com/Forkei/PipSqueekBot) | Personalidad de DJ y comentarios por canción |
| [VEXO](https://github.com/Axiom3D-YT/VEXO) | Motor de descubrimiento musical en un bot |
| [librespot](https://github.com/librespot-org/librespot) | Cliente Spotify en Rust; útil para estudiar límites, no para saltarse políticas |

Recomendación musical: filtrado colaborativo, similitud por contenido y decaimiento temporal. Lavalink: guías de heap y G1GC; para 1-10 reproductores, 128 MB suelen bastar.

## Diseño del DJ con IA (no implementado)

> Etiqueta: **diseñado, no implementado**. Hoy no hay DJ con IA en el bot ni en Studio.

Objetivo: un DJ que elija la siguiente canción, comente con voz propia y responda a peticiones en lenguaje natural sin romper nunca la reproducción. Opcional, configurable y degradable.

Proveedores:

| Proveedor | Uso | Notas |
|---|---|---|
| NVIDIA NIM hosted (`https://integrate.api.nvidia.com/v1`) | LLM y TTS iniciales | API compatible con OpenAI; free tier de prototipo (~40 RPM) |
| NVIDIA NIM self-hosted | Alternativa sin nube | Requiere GPU/contenedor |
| Piper / Kokoro local | TTS de respaldo | Sin red, menor calidad |
| OpenAI / ElevenLabs | Alternativa | Solo si el dueño lo configura |

El trait `DjProvider` abstrae `complete(prompt) -> Decision` y `synthesize(text) -> Audio`; NVIDIA es la implementación inicial, no una dependencia del diseño (ADR-009).

Cómo elige:

- Entrada: 10-20 candidatos (id, título, artista, duración, fuente, motivo) y contexto (hora, guild, pista actual, últimas 10, gustos, petición).
- Salida JSON estricta: `{"pick_id": "c03", "say": "...", "mood": "chill", "confidence": 0.82}`.
- Validación obligatoria: `pick_id` debe existir entre los candidatos y `say` tiene un máximo de 200 caracteres; si falla, se usa el siguiente candidato por puntuación y el DJ se calla.
- Para peticiones conversacionales se permite una única herramienta `search_candidates(query, limit)`; el LLM nunca recibe URLs libres ni ejecuta comandos del sistema.

Voz y pipeline:

1. El TTS NIM (`POST /v1/audio/synthesize`, multipart con `text`, `language` y `voice`) genera WAV u OGG Opus; para Lavalink, WAV es lo seguro.
2. El clip se sirve por HTTP local en una ruta aleatoria y con token, y se encola en Lavalink por la fuente `http`, justo después de la pista actual (no la corta).
3. Máximo un clip de voz cada 2 canciones; el archivo se borra al terminar y expira a los 5 minutos.
4. Si el TTS falla, el DJ escribe el texto en el chat y la música sigue.

Latencia objetivo: LLM 1-3 s (timeout 8 s), TTS 0,5-2 s, carga en Lavalink 0,2-1 s; para `/dj say`, menos de 3 s en total, con fallback a 10 s. El DJ elige mientras suena la pista actual, así que la latencia del LLM queda oculta.

Coste y seguridad: una llamada al LLM y una al TTS por canción como máximo, caché de decisiones, presupuesto diario configurable y apagado automático al agotarse. El LLM solo elige entre candidatos, el texto se sanea antes del TTS y del chat, y los logs de prompts no guardan secretos.

Evaluación y roadmap: 30 fixtures con JSON parseable, pick existente y texto válido; medir p50/p95; preferencia del dueño durante una semana. Pasos: DJ-1 elección + comentario de texto, DJ-2 voz TTS y cola de clips, DJ-3 peticiones en lenguaje natural, DJ-4 personalidad y memoria por guild, DJ-5 sets temáticos y modo fiesta.

## Recomendación y gustos (no implementado)

> Etiqueta: **diseñado, no implementado**.

Objetivo: que el bot aprenda lo que escucha cada persona y recomiende sin salir de Discord, sin subir datos y sin depender de Spotify.

Señales por evento (usuario, guild, pista, segundos escuchados, acción, momento), con pesos iniciales: pista completada (>80 %) +1,0; a medias (>40 %) +0,4; skip en <10 s −0,6; `voteskip` a favor −0,5; `/replay` o bookmark +1,2; emisora elegida +0,3 por género.

Modelo: registro append-only por usuario (`data/taste/<user_id>.jsonl`), agregados por artista y género con decaimiento exponencial (semivida 30 días), puntuación normalizada 0..1 y perfil local al usuario. SQLite cuando el volumen lo pida.

Recomendación: candidatos por afinidad (artista, género o relacionados), puntuación afinidad × frescura × novedad − penalización por repetir artista, diversidad con selección MMR y arranque en frío con autoplay y radio. Comandos previstos: `/taste` (ver y resetear), `/foryou [n]` y `/dj` automático.

Privacidad: todo local; `/taste reset` borra los datos del usuario y nada se envía a terceros salvo la búsqueda que ya hace Lavalink.

Métricas de éxito: aceptación >50 % frente a skips <10 s, diversidad de artistas y no repetir pistas en las últimas 50. Fases: registrar eventos y `/taste`; `/foryou` simple; `/dj` automático con diversidad; ajustar pesos con datos reales.

Token de YouTube: la Data API no reproduce audio; sirve para metadatos, listas y relacionados. Cuota por defecto de 10 000 unidades/día (`search.list` 100, `playlistItems.list` 1), así que se cachea y se usa solo donde aporta.

## Prioridades P0-P2

Resumen del ROADMAP original y de las propuestas del cuaderno:

| Prioridad | Tema | Estado |
|---|---|---|
| P0 | Prueba de reproducción real en voz con el stack completo | pendiente |
| P0 | Credenciales de Spotify en LavaSrc | pendiente (sin credenciales) |
| P0 | Import/export de playlists | hecho |
| P0 | Restaurar la cola tras un reinicio | hecho |
| P0 | Estaciones de radio personalizadas | hecho |
| P0 | SponsorBlock y normalización de volumen | propuesta |
| P1 | Perfil de gustos, `/foryou` y DJ automático | propuesta |
| P1 | `/previous` y bookmarks | en curso (`/previous` hecho) |
| P1 | Estadísticas y leaderboards | en curso (`/stats` hecho) |
| P1 | Permisos por comando y cooldowns | propuesta |
| P1 | Embeds premium (progreso, solicitante, duración) | en curso (duración total hecha) |
| P1 | Más idiomas (pt, fr, de) | propuesta |
| P2 | Panel web / reproductor | propuesta |
| P2 | Juegos y quiz musical | propuesta |
| P2 | Sharding y multi-instancia | aparcada |
| P2 | Canal de peticiones | bloqueado por el intent Message Content |
| P2 | App de escritorio | hecha hasta M2 |
| P2 | DJ con IA (texto y voz) | propuesta |

Capacidades que destacan frente a otros bots (comparativa completa en el historial): 34 comandos, 8 emisoras verificadas, EQ de 15 bandas, letras sincronizadas, sesiones restaurables, rol DJ y catálogo es/en.

## Pendiente conocido

| Pendiente | Motivo |
|---|---|
| Reproducción real en un canal de voz | Requiere que el usuario entre a voz y use el bot |
| Logs en la API | Necesitan un buffer circular de `tracing` |
| Modo remoto | OAuth, autorización y UI de login hechos; faltan el despliegue con TLS y la prueba e2e con una app OAuth real |
| Fuentes Spotify/Deezer | Requieren credenciales válidas |