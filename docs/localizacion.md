# Localización

> Cubetas, glosario, cobertura y ficheros de riesgo. El inventario completo de cadenas, archivo por archivo, queda en el historial de git (se retiró del repo al reorganizar la documentación).

## Cubetas y reglas

- **TRANSLATE**: `user_message()` de `src/error.rs`, respuestas efímeras de `on_error`, doc comments y `#[description]`, títulos/campos/footers de embeds, etiquetas de botones, mensajes de éxito y texto visible en `Status`, categorías y fallbacks.
- **KEEP_VALUE**: nombres de comandos y opciones, `off`/`track`/`queue`, presets, `custom_id` y códigos `pp`/`skip`/`vup`/`vdn`/`first`/`prev`/`next`/`last`, claves de `.env`, claves JSON/protocolo, URLs y datos externos.
- **KEEP_LOG**: `tracing::*` y los `#[error(...)]` de `src/error.rs` (y los `#[error(...)]` diagnósticos de `ConfigError`, que alimentan `Display`, no `user_message()`).
- **UPDATE_TEST**: asserts con texto inglés visible al usuario. Los asserts sobre `Display`, `custom_id`, preset o datos de configuración se marcan `KEEP_VALUE`/`KEEP_LOG` según corresponda.

`requiere_re-registro`: sí en cada `#[description]` y en cada doc comment. En la práctica el re-registro (`register_in_guild` con `DISCORD_GUILD_ID`, o `register_globally`) afecta a las descripciones enviadas a Discord; las doc comments internas se marcan igual por precaución.

Convención del inventario: `Lx-Ly` = rango; `Lx,Ly` = ocurrencias separadas. Los saltos de línea dentro de un literal se muestran como `\n` y los `|` dentro del texto se escapan como `\|`.

## Glosario

Tono: espanol neutro, claro y directo. Los nombres de comandos, opciones, valores y codigos se dejan en ingles.

### Mensajes de error efimeros (user_message)

- The bot is misconfigured. Please contact the server administrator. -> El bot está mal configurado. Contacta al administrador del servidor.
- Could not reach Discord. Please try again later. -> No se pudo conectar con Discord. Inténtalo de nuevo más tarde.
- Could not join the voice channel. Please check the bot's permissions. -> No se pudo unir al canal de voz. Revisa los permisos del bot.
- Playback failed. Please try again. -> Falló la reproducción. Inténtalo de nuevo.
- Volume must be between 0 and 150. -> El volumen debe estar entre 0 y 150.
- That queue position is invalid. -> Esa posición de la cola no es válida.
- That control is no longer valid. Use /nowplaying for fresh controls. -> Ese control ya no es válido. Usa /nowplaying para obtener controles nuevos.
- That position is invalid or outside this track. Use a value like 90 or 01:30. -> Esa posición no es válida o está fuera de la pista. Usa un valor como 90 o 01:30.
- Choose a loop mode: off, track, or queue. -> Elige un modo de repetición: off, track o queue.
- No active player here. Use /play first. -> No hay un reproductor activo aquí. Usa /play primero.
- The link or search query is invalid. -> El enlace o la búsqueda no es válida.
- You must join a voice channel before using this command. -> Debes unirte a un canal de voz antes de usar este comando.
- The queue is empty. -> La cola está vacía.
- Could not load track data. Please try again later. -> No se pudieron cargar los datos de la pista. Inténtalo de nuevo más tarde.
- Could not fetch lyrics. Please try again later. -> No se pudo obtener la letra. Inténtalo de nuevo más tarde.
- Something went wrong. Please try again later. -> Algo salió mal. Inténtalo de nuevo más tarde.
- This command can only be used in a server. -> Este comando solo se puede usar en un servidor.
- The bot lacks the permissions required for this command. -> Al bot le faltan permisos para este comando.
- You lack the permissions required for this command. -> Te faltan permisos para este comando.
- Invalid command syntax or input. -> Sintaxis o entrada del comando no válida.
- An internal error occurred. Please try again later. -> Ocurrió un error interno. Inténtalo de nuevo más tarde.

### Interfaz

- Queue -> Cola
- Queue is empty -> La cola está vacía
- Now Playing -> Reproduciendo
- Now playing: -> Reproduciendo:
- Duration -> Duración
- Added by -> Añadido por
- Requested by -> Solicitado por
- Artist -> Artista
- Status -> Estado
- Position -> Posición
- Queue Position -> Posición en la cola
- Volume -> Volumen
- Loop -> Repetición
- Filter -> Filtro
- Progress -> Progreso
- Page X of Y -> Página X de Y
- tracks in queue -> pistas en la cola
- …and {remaining} more tracks -> …y {remaining} pistas más
- Playlist added -> Playlist añadida
- Track added to queue -> Pista añadida a la cola
- Track removed -> Pista eliminada
- Track moved to front -> Pista movida al frente
- Track skipped -> Pista saltada
- Now playing the next queued track. -> Reproduciendo la siguiente pista de la cola.
- Playback stopped -> Reproducción detenida
- Queue cleared. Use /leave to disconnect. -> Cola vaciada. Usa /leave para desconectarte.
- Unknown user -> Usuario desconocido
- LIVE -> EN VIVO
- None -> Ninguno
- Disconnected -> Desconectado
- Playing (live) -> Reproduciendo (en vivo)
- Paused -> En pausa
- Playing -> Reproduciendo
- Pause -> Pausar
- Resume -> Reanudar
- Skip -> Saltar
- Stop -> Detener
- Vol + -> Vol. +
- Vol - -> Vol. -
- First -> Primero
- Previous -> Anterior
- Next -> Siguiente
- Last -> Último
- No description available -> Sin descripción disponible
- Discord Bot commands -> Comandos de Discord Bot
- …and more -> …y más
- Use /play to start • /queue to view the playlist -> Usa /play para empezar • /queue para ver la cola

### Controles interactivos

- Controls are only available in a server. -> Los controles solo están disponibles en un servidor.
- This control belongs to another server. -> Este control pertenece a otro servidor.
- This control has expired. Use /nowplaying. -> Este control ha caducado. Usa /nowplaying.
- Control failed -> Error en el control
- Queue pages are only available in a server. -> Las páginas de la cola solo están disponibles en un servidor.
- This queue page belongs to another server. -> Esta página de la cola pertenece a otro servidor.
- Queue unavailable -> Cola no disponible

### Categorias de ayuda

- Playback -> Reproducción
- Queue -> Cola
- Voice -> Voz
- Settings -> Ajustes
- Utility -> Utilidades

### Terminos de comandos

- Autoplay -> Reproducción automática
- Preset -> Preajuste
- Filter preset -> Preajuste de filtro
- 24/7 mode -> Modo 24/7
- Slash command -> Comando slash
- Guild -> Servidor
- Voice channel -> Canal de voz
- Latency -> Latencia
- Shuffle -> Aleatorizar
- Seek -> Buscar posición
- Track -> Pista
- Lyrics -> Letra

### Descripciones de comandos (doc comments y #[description])

Descripcion del comando (doc comment del comando, visible en Discord):

- Toggle autoplay to keep playing related tracks when the queue runs out. -> Activa o desactiva la reproducción automática de pistas relacionadas cuando la cola se agote.
- Apply an audio filter preset to the current player. -> Aplica un preajuste de filtro de audio al reproductor actual.
- Show all available commands grouped by category. -> Muestra todos los comandos disponibles agrupados por categoría.
- Show the most recently started tracks for this guild. -> Muestra las pistas reproducidas más recientemente en este servidor.
- Fetch lyrics for the current track or a custom query. -> Obtén la letra de la pista actual o de una búsqueda personalizada.
- Toggle 24/7 mode to keep the bot connected even when idle. -> Activa o desactiva el modo 24/7 para mantener el bot conectado aunque no esté sonando nada.
- Check bot health and latency. -> Comprueba el estado del bot y la latencia.
- Play a URL or search a YouTube query; queue it if something is playing. -> Reproduce una URL o busca en YouTube; la añade a la cola si hay algo sonando.
- Skip the current track and play the next queued track. -> Salta la pista actual y reproduce la siguiente en la cola.
- Stop playback and clear the queue, staying in the voice channel. -> Detiene la reproducción y vacía la cola, permaneciendo en el canal de voz.
- Set the player volume (0 muted, 100 default, 150 maximum). -> Ajusta el volumen del reproductor (0 silenciado, 100 predeterminado, 150 máximo).
- Pause the current track. -> Pausa la pista actual.
- Resume a paused track. -> Reanuda una pista pausada.
- Seek to an absolute position in the current track. -> Busca una posición absoluta en la pista actual.
- Show the current track, playback position, volume, loop mode, and filter. -> Muestra la pista actual, posición, volumen, modo de repetición y filtro.
- Set the guild's repeat mode: off, track, or queue. -> Establece el modo de repetición del servidor: off, track o queue.
- Show the current track and the first page of queued tracks. -> Muestra la pista actual y la primera página de las pistas en la cola.
- Remove one queued track by its 1-based position. -> Elimina una pista de la cola por su posición (empezando en 1).
- Play a queued track immediately by its 1-based position. -> Reproduce de inmediato una pista de la cola por su posición (empezando en 1).
- Move a queued track from one 1-based position to another. -> Mueve una pista de la cola de una posición a otra (empezando en 1).
- Clear all queued tracks without disconnecting from voice. -> Vacía la cola sin salir del canal de voz.
- Randomize the order of upcoming tracks. -> Aleatoriza el orden de las próximas pistas.
- Join your current voice channel. -> Únete a tu canal de voz actual.
- Leave the voice channel and clear the queue. -> Sal del canal de voz y vacía la cola.

Descripcion de opciones (atributo #[description]):

- Preset: bassboost, nightcore, vaporwave, 8d, karaoke, clear -> Preajuste de filtro: bassboost, nightcore, vaporwave, 8d, karaoke, clear
- Song title or 'Artist - Title' (defaults to current track) -> Título de la canción o 'Artista - Título' (por defecto, la pista actual)
- YouTube URL or search query -> URL de YouTube o término de búsqueda
- Volume level from 0 to 150 (100 = default) -> Nivel de volumen de 0 a 150 (100 = predeterminado)
- Position as 90, 01:30, or 00:01:30 -> Posición como 90, 01:30 o 00:01:30
- Loop mode: off, track, or queue -> Modo de repetición: off, track o queue
- Queue position to remove, starting at 1 -> Posición en la cola que se eliminará, empezando en 1
- Queue position to play next, starting at 1 -> Posición en la cola que se reproducirá a continuación, empezando en 1
- Current queue position, starting at 1 -> Posición actual en la cola, empezando en 1
- New queue position, starting at 1 -> Nueva posición en la cola, empezando en 1

Notas: los doc comments de módulo (`//!`) y los de helpers internos NO se traducen: documentan internals y no son visibles en Discord. Los valores `off`, `track`, `queue` y los presets `bassboost`, `nightcore`, `vaporwave`, `8d`, `karaoke`, `clear` se conservan literalmente dentro de las descripciones.

### Lote 4 (mensajes visibles de comandos)

- No track playing -> No hay ninguna pista reproduciéndose
- Provide a query, e.g. `/lyrics Bohemian Rhapsody Queen` -> Proporciona una búsqueda, p. ej. `/lyrics Bohemian Rhapsody Queen`
- Instrumental track -> Pista instrumental
- **{}** by {} has no lyrics. -> **{}** de {} no tiene letra.
- No lyrics found -> No se encontró letra
- Lyrics — {} -> Letra — {}
- Lyrics — {} • {} -> Letra — {} • {}
- Lyrics (part {} of {}) -> Letra (parte {} de {})
- Showing {} of {} parts • Source: LRCLIB -> Mostrando {} de {} partes • Fuente: LRCLIB
- Source: LRCLIB -> Fuente: LRCLIB
- Could not find lyrics for **{}**{} -> No se pudo encontrar la letra de **{}**{}
- by {} -> de {}
- Lyrics service is busy -> El servicio de letras está ocupado
- Please try again in a few seconds. -> Inténtalo de nuevo en unos segundos.
- *No tracks have played in this session yet.* -> *Todavía no se ha reproducido ninguna pista en esta sesión.*
- Recent tracks -> Pistas recientes
- No results found -> No se encontraron resultados
- No tracks matched your search. -> Ninguna pista coincide con tu búsqueda.
- Queue is full -> La cola está llena
- The queue is limited to {MAX_QUEUE_SIZE} tracks. -> La cola está limitada a {MAX_QUEUE_SIZE} pistas.
- **{title}** was added to the queue -> **{title}** se añadió a la cola
- Added **{added}** of {total} tracks from **{}** -> Se añadieron **{added}** de {total} pistas de **{}**
- Added {added} tracks from **{}** -> Se añadieron {added} pistas de **{}**
- Now playing the next track in the queue. -> Reproduciendo la siguiente pista de la cola.
- Volume updated -> Volumen actualizado
- Playback volume is now **{applied}** (100 = default). -> El volumen de reproducción es ahora **{applied}** (100 = predeterminado).
- Playback paused -> Reproducción en pausa
- The current track is paused. -> La pista actual está en pausa.
- Already paused -> Ya está en pausa
- The player is already paused. -> El reproductor ya está en pausa.
- Playback resumed -> Reproducción reanudada
- The current track is playing again. -> La pista actual se está reproduciendo de nuevo.
- Already playing -> Ya se está reproduciendo
- The player is not paused. -> El reproductor no está en pausa.
- Position updated -> Posición actualizada
- Seeked to {} -> Saltaste a {}
- Loop mode updated -> Modo de repetición actualizado
- Repeat mode is now **{}**. -> El modo de repetición es ahora **{}**.
- Page {page} of {pages} | {} tracks in queue -> Página {page} de {pages} | {} pistas en la cola
- Removed queue entry #{}. -> Se eliminó la entrada #{} de la cola.
- Now playing **{}**. -> Reproduciendo **{}**.
- Queue reordered -> Cola reordenada
- Moved entry #{from} to #{to}. -> Se movió la entrada #{from} a #{to}.
- Queue cleared -> Cola vaciada
- All queued tracks were removed. The current track keeps playing. -> Se eliminaron todas las pistas de la cola. La pista actual sigue reproduciéndose.
- Queue shuffled -> Cola aleatorizada
- Randomized {count} upcoming tracks. -> Se aleatorizaron {count} pistas próximas.
- Autoplay enabled -> Reproducción automática activada
- Related tracks will play automatically when the queue runs out. -> Las pistas relacionadas se reproducirán automáticamente cuando se agote la cola.
- Autoplay disabled -> Reproducción automática desactivada
- Playback will stop when the queue runs out. -> La reproducción se detendrá cuando se agote la cola.
- Filter applied -> Filtro aplicado
- Playback filter is now **{label}**. -> El filtro de reproducción es ahora **{label}**.
- 24/7 mode enabled -> Modo 24/7 activado
- The bot will stay connected even when idle or alone. -> El bot permanecerá conectado aunque esté inactivo o solo.
- 24/7 mode disabled -> Modo 24/7 desactivado
- The bot will leave after 180 seconds of inactivity. -> El bot saldrá después de 180 segundos de inactividad.
- Checking...\n{description} -> Comprobando...\n{description}
- Joined voice channel -> Te has unido al canal de voz
- Ready to play music with /play. -> Listo para reproducir música con /play.
- Queue cleared. -> Cola vaciada.
- Left voice channel -> Has salido del canal de voz

## Nunca traducir

`off`, `track`, `queue`, `bassboost`, `nightcore`, `vaporwave`, `8d`, `karaoke`, `clear`, nombres de comandos y opciones, `custom_id`, códigos `pp`/`skip`/`vup`/`vdn`/`first`/`prev`/`next`/`last`, claves de `.env`, claves JSON/protocolo, URLs y datos externos, `tracing` y `#[error(...)]`.

## Cobertura

Base: v0.14.4. Estado: lotes 1-5 hechos.

| Lote | Ambito | Estado | Verificacion |
|---|---|---|---|
| 1 | user_message() y respuestas de on_error | HECHO: Sentinel APPROVED; fmt/check/clippy/build verdes; 129 tests en verde con cargo test --release --locked | debug test bloqueado en Windows GNU por lavalink-rs DLL; CI de Ubuntu usa debug y no se ve afectado |
| 2 | embeds, campos, etiquetas de botones y mensajes de exito | HECHO: Sentinel APPROVED; fmt/check/clippy/build verdes; 129 tests en verde con cargo test --release --locked | custom_id, codigos, Off/off, presets, tracing y #[error] intactos; commands_registered no ejecutado (sin token) |
| 3 | doc comments y #[description] de comandos | HECHO: Sentinel APPROVED; fmt/check/clippy/build verdes; 129 tests en verde con cargo test --release --locked | descripciones <=100 caracteres; re-registro real pendiente (no se repitió para no desconectar Muse) |
| 4 | cadenas visibles pendientes en src/commands/*.rs | HECHO: Sentinel APPROVED; fmt/check/clippy/build verdes; 129 tests en verde con cargo test --release --locked | git diff --check verde; tests sin cambios; LIVE -> EN VIVO coherente |
| 5 | glosario, inventario y cobertura | HECHO: Sentinel APPROVED | totales por cubeta abajo |

Totales por cubeta del inventario histórico:

| Cubeta | Filas |
|---|---:|
| TRANSLATE | 170 |
| KEEP_VALUE | 64 |
| KEEP_LOG | 79 |
| UPDATE_TEST | 10 |
| KEEP_TECH | 196 |
| **Total** | **519** |

> Conteo: el inventario histórico sumó 519 filas; el cierre del lote 5 anotó 513. La discrepancia quedó sin resolver y se conserva aquí como registro; la cifra detallada es la del inventario.

Regla: un lote solo se marca como hecho cuando la verificación está en verde y la revisión independiente da APPROVED.

Notas de los lotes:

- **Lote 3**: se tradujeron las descripciones visibles de los comandos slash en `src/commands/`: los doc comments `///` que poise expone como `Command::description` y los atributos `#[description]` de las opciones. En poise 0.7.1 el primer párrafo del doc comment es la descripción que Discord muestra. Se dejaron en inglés los doc comments de módulo (`//!`) y los de helpers internos porque documentan internals y no se muestran en Discord. Todas las descripciones resultantes miden 100 caracteres o menos. Requiere re-registro con `DISCORD_GUILD_ID` para que Discord reciba las descripciones en español.
- **Lote 2**: se tradujo el texto visible de `src/ui/embeds.rs`, `src/ui/now_playing.rs`, `src/ui/components.rs`, `src/ui/controls.rs` y `src/commands/help.rs`. El fallback `None` y su assert pasaron a `Ninguno`; `Off` se conserva por ser un loop mode KEEP_VALUE. No cambiaron `custom_id`, códigos de control, nombres de comandos, plantillas Markdown, placeholders, emojis ni `&'static str`.
- **Lote 4**: se tradujeron títulos, descripciones, footers y fallbacks visibles en `src/commands/` y el `.unwrap_or` de `queue.rs`. Se conservaron placeholders, Markdown, emojis, LRCLIB, nombres de comandos, `off`/`track`/`queue`, presets, `custom_id`, `tracing`, `#[error(...)]` y los datos de tests internos. No había asserts con el texto inglés de estas cadenas, así que no se modificó ningún test.
- **Nota post-base**: tras añadir las funciones posteriores a la base (`/playnext`, seek relativo, `/replay`, `/voteskip`, `/settings`, `/playlist` con import/export, persistencia de ajustes, `/previous`, duración total en `/queue`, tiempo restante, radio personalizada y restauración de sesión), la suite tiene 283 tests (incluida la API de Studio M0-M2 y los lotes de seguridad R2-R5); los lotes 1-5 se cerraron con 129.

## Ficheros de mayor riesgo

Ordenados por cantidad de texto traducible y asserts que deben cambiar en el mismo lote:

| Archivo | TRANSLATE | UPDATE_TEST | requiere_re-registro | Riesgo |
|---|---:|---:|---:|---:|
| `src/commands/queue.rs` | 26 | 0 | 14 | 60 |
| `src/commands/playback.rs` | 25 | 0 | 11 | 56 |
| `src/error.rs` | 17 | 7 | 1 | 55 |
| `src/lyrics.rs` | 26 | 0 | 26 | 52 |
| `src/ui/embeds.rs` | 20 | 0 | 7 | 40 |
| `src/commands/lyrics.rs` | 18 | 0 | 3 | 38 |
| `src/ui/controls.rs` | 19 | 0 | 7 | 38 |
| `src/ui/now_playing.rs` | 14 | 2 | 4 | 34 |
| `src/commands/play.rs` | 12 | 0 | 3 | 26 |
| `src/audio/autoplay.rs` | 13 | 0 | 13 | 26 |

Notas de riesgo: `src/error.rs` separa `Display` (KEEP_LOG) de `user_message()` (TRANSLATE) y tiene 7 asserts; `src/ui/components.rs` mezcla etiquetas traducibles con `custom_id` y códigos que no se tocan; `src/ui/now_playing.rs` y `src/ui/controls.rs` tienen texto efímero y fixtures con `Off`/`None`; `src/bot.rs` re-registra comandos en cada arranque; `src/commands/playback.rs`, `queue.rs` y `help.rs` concentran `#[description]` y mensajes de éxito.