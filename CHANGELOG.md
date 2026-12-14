# Changelog

All notable changes to Discord Bot are documented in this file.
The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/)
and versions follow Semantic Versioning. The authoritative version is declared
in `Cargo.toml`.

## [Unreleased]

### Added

- `GET /api/v1/users/{id}/stats` returns a user's listening stats (tracks, seconds, completed, skipped, streak and top artists) with the same authorization as the rest of user data, and Studio gains an `Estadísticas` tab with KPI cards for them.

- `/stats [usuario]` shows per-user listening statistics (tracks played, total time, completed/skipped tracks, top artists and streak), persisted in `data/stats.json` and capped at 5000 users with 25 artists each. Aggregates are keyed by Discord user id, falling back to the display name for tracks queued before ids were stored.
- Library and settings endpoints over the authenticated API (M2): `GET|PUT /api/v1/guilds/{id}/settings`, `GET /api/v1/guilds/{id}/history`, `GET|POST /api/v1/users/{id}/playlists` and `GET|DELETE /api/v1/users/{id}/playlists/{name}`. `POST /api/v1/users/{id}/playlists` saves the queue of the guild given in the body; invalid settings answer `400` without partial writes, and saving the queue without a player answers `409`.
- Rate limiting on the API: fixed windows per bearer principal (120/min) and per client IP (300/min), answering `429 rate_limited` with `Retry-After`. `X-Forwarded-For` is only trusted from the loopback proxy. Sensitive actions (Discord login, logout, session revoke, settings and playlist changes) emit audit lines with just the action and outcome, never ids or tokens.
- `GET /api/v1/health` answers `200 ok` or `503 degraded` from the Lavalink state, ready for uptime monitors. With `ALERT_WEBHOOK_URL`, a background monitor posts each Lavalink up/down transition to the Discord webhook without ever logging its URL.
- Player, queue and radio control over the authenticated API (M1): `GET /api/v1/guilds/{id}/player`, `POST .../player/play|pause|resume|skip|stop|seek`, `PUT .../player/volume`, `GET|POST /api/v1/guilds/{id}/queue`, `DELETE .../queue/{index}`, `POST .../queue/{index}/jump`, `POST .../queue/shuffle`, `GET /api/v1/radio/stations` and `POST /api/v1/guilds/{id}/radio`. A WebSocket at `/api/v1/events` sends `hello` once and then a `player` snapshot every two seconds only for guilds whose state changed. Every route reuses the command operations under the per-guild lock and answers `application/problem+json` with stable codes (`no_player`, `queue_full`, `invalid_index`, `invalid_volume`, `invalid_seek`, `invalid_query`, `invalid_station`, `lavalink_error`, `empty`, `loop_active`). The API never joins voice by itself: without an existing player it answers `409 no_player` and points to `/join`. Queue shuffle rejects with `409 loop_active` while a repeat mode is on.
- Minimal authenticated HTTP API for Discord Bot Studio (M0): `GET /api/v1/status` and `GET /api/v1/guilds` behind an `Authorization: Bearer` token, with `application/problem+json` errors and a JSON 404. It runs on its own OS thread with a multi-thread runtime and shuts down with the bot. Configured by `API_ENABLED`, `API_BIND`, `API_PORT` and `API_TOKEN`; when no token is set, a 32-byte secret is generated once into `data/api_token` with owner-only permissions and never logged.
- Session restore after a restart: every track start snapshots the current track and the remaining queue in `data/sessions.json` (100 tracks per guild, 200 guilds, 24-hour expiry), and `/join` replays it into an empty player, reporting how many tracks were restored or skipped. `/leave` clears the guild's snapshot.
- `/playlist import <url> [name]` imports a playlist or single track from a URL, defaulting to the source playlist name and reporting tracks dropped over the 25-track limit.
- `/playlist export <name>` downloads a saved playlist as a stable JSON file (`version`, `name`, `tracks`).
- `/playnext` queues a track right after the current one.
- `/seek` accepts relative offsets such as `+15` or `-30`.
- `/replay` restarts the current track from the beginning.
- `/previous` replays the track started before the current one from the guild history, skipping internal loop copies.
- `/voteskip` skips once a majority of listeners in the channel agrees.
- Now Playing controls include seek back/forward buttons.
- `/help` now groups `now_playing`, `loop_mode`, `replay` and `voteskip` under playback.
- `/settings` configures a DJ role that gates `/skip`, `/stop`, `/queueclear` and `/leave`; guild settings persist in `data/settings.json` across restarts. Volume, loop mode, 24/7 and autoplay are saved too; volume, track repeat, 24/7 and autoplay are restored when the guild session is created (queue repeat needs `/loop` again after a restart).
- `/playlist save|load|list|delete` stores up to 10 playlists per user (25 tracks each) in `data/playlists.json`.
- `/eq <band> <gain>` adjusts the 15-band equalizer; applying a filter preset resets it.
- `/search <query>` offers five YouTube results in a select menu; choosing one plays or queues it.
- `/lyrics` follows playback live when LRCLIB returns synced lyrics: a cancellable task edits the message with the active line, stopping on track change.
- A locale catalog (`es`/`en`) localizes bot and playlist error messages; `/settings language` stores the preference per guild and everything else still falls back to Spanish.
- `/radio [station]` plays one of eight curated live radio stations (verified through Lavalink) or lists them. `DISCORD_BOT_RADIO_EXTRA` adds custom stations (`id|name|genre|url`, entries separated by `;`) without touching the code or the catalog.
- `/queue` shows the total playable duration in its footer.
- `/now_playing` shows the remaining time next to the position.
- Session/API now expose Discord `username`/`global_name`; Studio shows the display name.
- API integration coverage for playback-control authorization gating.

### Changed

- Reorganizada la documentación (Discord Bot).
- Renombrado del proyecto a Discord Bot: paquete y binario `discordbot`, variables `DISCORD_BOT_*` (los nombres legados `WAVEMELO_*` se siguen aceptando), servicio systemd y repositorio `CGLexe/discordbot`. El historial de versiones anteriores no se reescribe.
- Command palette traps Tab focus inside the panel.
- Studio packages aligned to version 0.14.4.

### Discord Bot 0.14.4

First release in this repository. Migration notes:

- Environment variables are `DISCORD_BOT_*`; the legacy `WAVEMELO_*` names are still accepted as a fallback.
- Data volume is `discordbot-data`: in existing deployments, rename or copy the previous volume.
- Paths are `/opt/discordbot` and the service is `discordbot.service`.
- Release assets are named `discordbot-v0.14.4-*`.

## [0.14.4] - 2026-11-29

### Added

- A zero-OAuth Proof-of-Origin token sidecar. `yt-potoken` mints
  `{poToken, visitorData}` pairs with BotGuard on the stack's own egress IP —
  no Google account, no OAuth client, no manually pasted credential — and
  publishes no host port, so the unauthenticated endpoint stays reachable only
  from the internal bridge network.
- `pot-init` renders `plugins.youtube.pot` from a fresh pair into the shared
  `lavalink-config` volume before the node starts. It exits 0 whether or not
  minting worked, so a provider outage degrades to "no token" rather than
  blocking startup.
- `pot-refresh` re-mints every 30 minutes and hot-swaps the pair through the
  plugin's documented `POST /youtube` route, because `youtube-source` 1.18.2
  reads `pot` only at boot and would otherwise pin a token that quietly expires.

### Changed

- `lavalink/application.yml` is now rendered through the `lavalink-config`
  volume and copied into place before `exec`ing the image's own `java -jar`.
  A named volume can only mount at a directory, and mounting one over
  `/opt/Lavalink` would shadow the node's 100 MB jar.
- The documented client order stays `MWEB`, `WEB`, `TVHTML5_SIMPLY`, `MUSIC`.
  The sidecar adds `pot` without touching it; see the release notes for the
  measurements behind that decision.

### Notes

- Measured honestly, and this is the headline: **the PO Token does not unlock
  Opus on this IP.** It is genuinely applied — the node logs
  `Applying poToken and visitorData to WEB & WEBEMBEDDED client` and playback
  URLs carry `pot=` — but `youtube-source` only passes it to `WEB` and
  `WEBEMBEDDED`, and YouTube serves both SABR-only from here. A same-node A/B
  with 10 paced tracks each returned **1/10 resolved with `pot` and 1/10
  without**, muxed `itag=18` in both cases. Audio therefore remains muxed
  `itag=18` via `MWEB`, unchanged from 0.14.3. The sidecar is kept because it
  costs ~145 MiB and removes the "Sign in to confirm you're not a bot" failure
  class as soon as YouTube offers real formats to `WEB` again — not because it
  improved anything today.
- `TVHTML5_SIMPLY` is the only client that ever returned Opus here (`itag=251`,
  `audio/webm`), and only for 1 of 20 tracks before bot-checking blocked the
  rest. Leading with it took median stream-open latency from 891 ms to 1477 ms
  with a 12.2 s outlier, so it stays a fallback.

## [0.14.3] - 2026-11-29

### Fixed

- Track transitions that stalled for 4–5 seconds no longer occur on the common
  path. The delay was never in the Rust queue: a clean Lavalink
  `TrackEnd` → `TrackStart` pair measured 0–7 ms in production. Every multi-second
  gap followed a `track_exception` whose message was
  `All clients failed to load the item`, after which the YouTube plugin walked
  the rest of the client list before giving up. Client selection is now ordered
  so the first entry is the client that actually resolves streams here. La conclusión:
  la demora venía de la cascada de clientes de YouTube y del buffer corto, no de la
  cola de Rust.
- Track-repeat mode no longer risks falling through to the next real queue
  entry when a `TrackEnd` arrives late. Replenishment is now derived from the
  queue Lavalink has already advanced — the handler tops the front back up to a
  fixed number of buffered copies — instead of reacting to a marker on the
  ended track. That makes a duplicate or reordered `TrackEnd` a no-op rather
  than an extra queued copy.
- `track_exception` and `track_stuck` log lines now carry the track identifier,
  title and exception cause. Previously a decode failure and a dead track were
  indistinguishable in the logs, because both appeared only as a free-form
  message.

### Changed

- YouTube client list is now `MWEB, WEB, TVHTML5_SIMPLY, MUSIC`, measured on the
  production IP with 10 paced loads per client:

  | Client | Resolved | Note |
  | --- | --- | --- |
  | `MWEB` | 10/10 | only `itag=18` (muxed MP4) |
  | `WEB` | 1/10 | SABR-only formats for the rest |
  | `TVHTML5_SIMPLY` | 1/10 | |
  | `WEBEMBEDDED` | 0/10 | "This video is unavailable" |
  | `ANDROID_VR` | 1/10 | "This video requires login" |
  | `MUSIC` | 0/10 | no format support (metadata/search only) |

  `WEBEMBEDDED` and `ANDROID_VR` are removed: neither could serve a track
  without a credential, so they only added failing branches. `MUSIC` is kept
  for search and playlist metadata but pinned to `playback: false` via
  `clientOptions`, so it is no longer consulted for playback. `MWEB` leads
  because it is the only client that reliably returns a playable stream.
- Lavalink buffer tuning: `bufferDurationMs` 400 → 600 and
  `trackStuckThresholdMs` 10000 → 15000. `frameBufferDurationMs` (5000) and
  `opusEncodingQuality` (10) are unchanged, because measurement showed the
  observed jitter fits inside a 600 ms ring buffer and raising the others
  further only delays discovering a broken stream.
- The youtube plugin logger is set to `DEBUG` so each track records which client
  served it. Measured cost is about three extra log lines per track; it is the
  only way to attribute a playback failure to a specific client.
- Removed `GuildState::manual_transition`, `last_loop_start`,
  `mark_manual()` and `take_manual()`. The flag was written by
  `/loop` but never read by any event handler, so it could not affect
  behaviour; keeping it implied a coordination mechanism that did not exist.

### Added

- `TRACK_LOOP_BUFFER`, `leading_loop_copies` and `track_loop_deficit` in
  `src/audio/looping.rs`, with tests asserting that leading copies are counted
  correctly, that a deficit refills but never over-fills, and that repeated
  replenishment converges instead of growing the queue.

## [0.14.2] - 2026-11-29

### Fixed

- `/queue` pagination no longer fails with Discord `HTTP 400`
  (`COMPONENT_CUSTOM_ID_DUPLICATED`, error code `50035`). Every navigation
  button now carries its action slot in the `custom_id`
  (`wavemelo:queue:<guild>:<first|prev|next|last>:<page>`), so buttons that
  resolve to the same page — including all four buttons on a one-page queue —
  are still unique. Discord rejects duplicate `custom_id`s even when the
  buttons are disabled.
- Component parsing accepts the new five-field ID shape and rejects the
  previous `wavemelo:queue:<guild>:<page>` form, unknown action slots, and
  non-canonical numbers.
- Navigation now resolves from the button's action and the page that was on
  screen against the freshly collected page count, so a queue that shrank
  between render and click stays in bounds.

### Added

- Regression tests asserting that every rendered `/queue` pagination row has
  strictly unique `custom_id`s for one-page, first-page, middle-page, and
  last-page states, including the serialized IDs Discord actually receives.
- `QueueAction`, `queue_target_page`, and the extended `queue_custom_id` /
  `parse_queue_custom_id` helpers in `src/ui/components.rs`.

## [0.14.1] - 2026-11-29

### Fixed

- `/lyrics` now resolves YouTube-sourced tracks that previously reported "No
  lyrics found". Video titles and channel names are cleaned before lookup:
  `VEVO` and ` - Topic` channel suffixes are stripped, and upload decorations
  such as `(Visualizer)`, `(Official Video)`, `(Official Audio)`, and
  `[Lyrics]` are removed from titles.
- When the exact `track_name`/`artist_name` lookup returns `404`, `/lyrics`
  falls back to LRCLIB's `/api/search?q=<cleaned title>` endpoint, so
  `Artist - Title` YouTube uploads still match canonical records.
- The artist is recovered from the title prefix for squashed channel names
  such as `SteveLacyVEVO`, while meaningful parentheses (`(Live)`,
  `(feat. …)`) and hyphenated titles are left intact.

## [0.14.0] - 2026-11-29

### Added

- `/lyrics [query]` slash command fetches lyrics from the keyless LRCLIB
  service, defaulting to the currently playing track or accepting a
  `Artist - Title` query.
- `src/lyrics.rs`: a reusable `LyricsClient` (shared connection pool, 8-second
  timeout, identifying `User-Agent`) plus pure helpers for response parsing,
  synced-timestamp stripping, chunking, and query splitting.
- `/help` slash command lists every command grouped by category, generated
  from the live poise command registry.

### Changed

- `BotData` carries a `LyricsClient` built once at startup.
- Long lyrics are rendered across up to ten embeds within Discord's
  description limit; `404` shows a friendly not-found reply and `429` asks the
  user to retry shortly.
- Synced lyrics are used as a plain-text fallback with `[MM:SS.xx]` prefixes
  removed, preserving the original language and non-timestamp labels.
- The `BotError` type gains a `Lyrics` variant with a safe user-facing message.

## [0.13.0] - 2026-11-28

### Added

- `/autoplay` slash command toggles per-guild autoplay of related tracks.
- `src/audio/autoplay.rs`: YouTube Mix resolution (`watch?v=<id>&list=RD<id>`)
  with a `ytsearch:` title/artist fallback, identifier-based dedup against a
  bounded 20-entry history, and a three-failure budget that pauses autoplay.
- `recent_identifiers` history in guild state, recorded on every track start.
- Cancellable `AutoplayControl` task slot with generation checks; the final
  play is serialized under the per-guild operation lock and re-verified.

### Changed

- `on_track_end` spawns autoplay resolution for natural finishes with an empty
  queue and loop mode off; resolution never blocks the event handler.
- `/play`, `/skip`, `/stop`, and forced voice disconnects cancel any pending
  autoplay task; `GuildStateRegistry::remove` cancels it on cleanup.

## [0.12.0] - 2026-11-28

### Added

- `/247` slash command toggles per-guild 24/7 mode, suppressing auto-leave.
- Smart 180-second auto-leave when the bot is alone in a voice channel or idle
  with an empty queue, driven by a cancellable Tokio task per guild.
- `src/audio/idle.rs` with a pure decision function, cached listener counter,
  and a generation-based `IdleControl` primitive.

### Changed

- `on_track_end` re-evaluates the idle countdown for every end reason
  (including manual `/stop`); loop replenishment remains scoped to natural
  `Finished` ends.
- `on_track_start` and voice-state updates refresh the idle countdown.
- `send_voice_state_update` takes the shard messenger directly so background
  tasks can disconnect without a per-event Serenity `Context`.
- The `Ready` handler installs runtime handles in the guild-state registry for
  use by Lavalink event handlers and background timers.
- `GuildStateRegistry::remove` cancels any armed countdown before dropping the
  session.

## [0.11.0] - 2026-11-28

### Added

- `/filter <preset>` with six Lavalink-backed presets: `bassboost`,
  `nightcore`, `vaporwave`, `8d`, `karaoke`, and `clear`.
- Autocomplete for filter preset names.
- `src/audio/filters.rs` with pure preset builders and deterministic tests.

### Changed

- Active filter state is stored in guild state for `/nowplaying` display.

## [0.10.0] - 2026-11-28

### Added

- `/shuffleq` randomizes upcoming tracks with a time-seeded Fisher-Yates
  shuffle; blocked while loop mode is active to preserve marker semantics.
- `/history` shows the most recent tracks from bounded in-process state.
- Interactive `/queue` pagination with `wavemelo:queue:<guild>:<page>` buttons
  for First/Previous/Next/Last navigation.
- Pure pagination helpers with boundary tests.

## [0.9.0] - 2026-11-28

### Added

- Interactive Now Playing controls: pause/resume, skip, stop, and volume +/-.
- Strict component-ID grammar with canonical numeric fields, generation
  stamps, and guild binding; foreign or malformed IDs are ignored or rejected.
- Generation counters invalidate old buttons after any track transition,
  preventing duplicate skips and stale controls.

### Changed

- `/nowplaying` now renders from a single shared player snapshot used by both
  commands and component interactions.
- All interactive controls require the actor to be in the bot's voice channel.

## [0.8.0] - 2026-11-28

### Added

- Slash-command autocomplete: `/loop` suggests `off`, `track`, and `queue`;
  `/play` suggests up to five recently played titles from bounded local
  history.
- Pure autocomplete helpers with Unicode-safe 100-character clipping and
  case-insensitive filtering, covered by deterministic tests.

### Changed

- Track starts now update bounded per-guild history, enabling query suggestions
  without external services or network calls.

## [0.7.1] - 2026-11-28

### Fixed

- Refreshed `Cargo.lock` so the v0.7.0 dependency manifest matches the declared
  package version and all `--locked` gates succeed from a clean checkout.

## [0.7.0] - 2026-11-28

### Added

- `/queueremove`, `/queuejump`, `/queuemove`, and `/queueclear` slash commands
  with strict 1-based index validation performed before any queue mutation.
- Pure queue helpers (`zero_based`, `move_indices`, `reordered`, `jump_plan`)
  with deterministic tests for boundaries, empty queues, and reorder safety.
- Same-voice-channel authorization for every queue management command.

### Changed

- `/queueclear` also clears the saved queue-loop snapshot so repeat cycles
  cannot resurrect removed tracks.

## [0.6.0] - 2026-11-28

### Added

- Per-guild session registry shared with Lavalink event handlers, with atomic
  loop-mode state and bounded queue snapshots that never hold locks across
  network operations.
- `/loop <off|track|queue>` with buffered repeat copies so track and queue
  looping survive Lavalink's automatic advance timing.
- Internal loop markers are stripped from the real queue when loop mode
  changes or is disabled, keeping user tracks authoritative.
- Deterministic tests for loop transitions, bounded snapshots, marker handling,
  and registry lifecycle.

### Changed

- `/nowplaying` now reports the guild's stored loop mode and active filter.
- Lavalink user data now carries the guild state registry for safe event-side
  coordination.

## [0.5.0] - 2026-11-28

### Added

- `/seek <position>` supporting `90`, `01:30`, and `00:01:30` formats with
  strict validation, checked conversion, live/non-seekable rejection, and
  out-of-bounds protection.
- `/nowplaying` with track title, URL, artist, requester, position, duration,
  volume, loop mode, active filter, status, and a responsive progress bar.
- Pure seek parsing/validation and progress-bar modules with deterministic
  tests for malformed input, overflow, and live streams.

## [0.4.0] - 2026-11-28

### Added

- `/volume <0..150>`, `/pause`, and `/resume` slash commands, backed by a
  shared playback operations module so future interactive controls reuse the
  same behavior.
- Same-voice-channel authorization and active-player checks for all new
  playback controls.
- Structured INFO telemetry for volume and pause-state transitions.
- Deterministic tests for volume boundaries and strict text parsing.

### Changed

- Repeated `/pause` and `/resume` requests are idempotent and report their
  current state instead of issuing redundant Lavalink updates.

## [0.3.0] - 2026-11-28

### Added

- A deterministic regression test that scans `src/**/*.rs` and rejects Thai
  Unicode characters (U+0E00–U+0E7F), enforcing the English-only source policy.
- Tests for Unicode-safe truncation boundaries, including small limits.

### Changed

- All bot-controlled command responses, embeds, errors, and help text are now
  professional English.
- External track metadata, user queries, and search results remain unmodified.
- `README.md` now documents the English-only reply policy.
- `truncate()` no longer returns a string longer than the requested limit.

### Removed

- All Thai-language literals from `src/` and their obsolete test expectations.

## [0.2.0] - 2026-11-28

### Added

- Lavalink v4 playback backend via `lavalink-rs` 0.15.0 and Lavalink 4.2.2.
- `youtube-plugin` 1.18.2 and optional LavaSrc 4.8.3 sources (off by default).
- Docker Compose deployment with health checks and an internal `yt-cipher`
  sidecar for zero-OAuth YouTube deciphering.
- Slash commands: `/ping`, `/play`, `/skip`, `/stop`, `/queue`, `/join`,
  `/leave`.

### Changed

- Replaced the local Songbird/Symphonia/yt-dlp pipeline with Lavalink.
- Per-guild operation locks serialize playback transitions.
- Secrets are redacted in `Debug` output and excluded from user-facing errors.

### Removed

- Local audio decoding, yt-dlp subprocess, metadata cache, prefetch, and
  singleflight modules.

## [0.1.0] - 2026-11-27

- Initial release with a local audio pipeline, 64 tests, and a 14.55 MiB
  Windows release binary. Historical details are kept in the git history.
