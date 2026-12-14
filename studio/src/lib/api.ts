/**
 * Piezas compartidas del cliente de la API del bot: traducción de errores del
 * problem JSON y normalización de los eventos del websocket.
 */

/** Texto en español para cada `code` estable del problem JSON del bot. */
const API_ERRORS: Record<string, string> = {
  no_player: 'No hay reproductor: únete a un canal de voz desde Discord con /join.',
  queue_full: 'La cola está llena.',
  invalid_index: 'Esa posición de la cola no existe.',
  invalid_volume: 'El volumen debe estar entre 0 y 150.',
  invalid_seek: 'Esa posición no es válida.',
  invalid_query: 'La búsqueda está vacía o no es válida.',
  invalid_station: 'Esa emisora no existe.',
  lavalink_error: 'El backend de audio no pudo completar la petición.',
  empty: 'No se encontró nada.',
  loop_active: 'Desactiva la repetición con /loop_mode off antes de barajar la cola.',
  invalid_dj_role: 'Ese rol DJ no es válido.',
  invalid_locale: 'Ese idioma no está soportado.',
  invalid_loop_mode: 'La repetición debe ser off, track o queue.',
  invalid_setting: 'La petición no es válida.',
  invalid_user: 'Ese id de usuario no es válido.',
  invalid_guild_id: 'Ese id de servidor no es válido.',
  playlist_not_found: 'Esa playlist no existe.',
  invalid_playlist_name: 'El nombre de la playlist está vacío o es demasiado largo.',
  too_many_playlists: 'Ya tienes el máximo de playlists.',
  empty_playlist: 'No hay nada que guardar como playlist.',
  storage_error: 'El bot no pudo guardar el cambio.',
  unauthorized: 'Token inválido o ausente.',
  forbidden: 'No tienes permiso para esa acción.',
  oauth_disabled: 'El bot no tiene configurado el login de Discord.',
  oauth_rejected: 'Discord rechazó el inicio de sesión.',
  discord_unavailable: 'No se pudo contactar con Discord.'
};

/**
 * Código estable de un error del bot.
 *
 * El puente de Tauri resume el problem JSON como `mensaje [code status]`, así
 * que el código viaja al final del texto; sin código devuelve `null`.
 */
export function errorCode(message: string): string | null {
  const match = /\[([a-z0-9_]*)\s+\d{3}\]\s*$/i.exec(message);
  return match?.[1] ? match[1] : null;
}

/**
 * Traduce un error del bot usando su `code` del problem JSON.
 *
 * Si el código no tiene traducción (o el error no trae código) devuelve el
 * mensaje original tal cual.
 */
export function explain(message: string): string {
  const code = errorCode(message);
  return (code && API_ERRORS[code]) || message;
}

/** Un mensaje ya decodificado del websocket de eventos del bot. */
export type BotEvent = { type?: string; guild?: string; data?: unknown };

/** Decodifica un payload crudo de eventos; `null` si no es un objeto JSON. */
export function parseBotEvent(payload: string): BotEvent | null {
  try {
    const value: unknown = JSON.parse(payload);
    if (typeof value !== 'object' || value === null || Array.isArray(value)) return null;
    return value as BotEvent;
  } catch {
    return null;
  }
}

/**
 * Datos del evento `player` para el servidor indicado.
 *
 * Devuelve `null` para eventos de otro tipo, de otro servidor o mal formados.
 */
export function playerEventData(payload: string, guild: string | null): unknown | null {
  if (!guild) return null;
  const event = parseBotEvent(payload);
  if (event?.type !== 'player' || event.guild !== guild || !event.data) return null;
  return event.data;
}

/**
 * Formatea una duración en milisegundos como `m:ss` o `h:mm:ss`.
 *
 * Una duración desconocida (`null`) se muestra como `--:--`; nunca como
 * «EN VIVO», que es una etiqueta del reproductor y no de la cola.
 */
export function formatDuration(ms: number | null): string {
  if (ms === null || !Number.isFinite(ms) || ms < 0) return '--:--';
  const total = Math.floor(ms / 1000);
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = total % 60;
  return h > 0
    ? `${h}:${String(m).padStart(2, '0')}:${String(s).padStart(2, '0')}`
    : `${m}:${String(s).padStart(2, '0')}`;
}

/** Identidad de una sesión de Discord tal como la expone el bot. */
export type SessionIdentity = {
  user_id: string;
  username?: string | null;
  global_name?: string | null;
};

/** Sesión recién emitida por el login de Discord (el token solo se devuelve una vez). */
export type LoginSession = SessionIdentity & { token: string; expires_at: number };

/**
 * Nombre visible de la sesión: `global_name`, luego `username` y, si el bot
 * no envió ninguno (sesiones antiguas), el id de usuario.
 */
export function sessionDisplayName(identity: SessionIdentity | null | undefined): string {
  if (!identity) return '';
  return identity.global_name?.trim() || identity.username?.trim() || identity.user_id;
}

/** Si una sesión OAuth (`expires_at` en segundos Unix) ya caducó. */
export function sessionExpired(expiresAt: number | null, nowMs: number = Date.now()): boolean {
  return expiresAt !== null && expiresAt * 1000 <= nowMs;
}

/** Si un error del bot significa token ausente, inválido o caducado. */
export function unauthorized(message: string): boolean {
  return message.includes('(401)') || errorCode(message) === 'unauthorized';
}

/** La búsqueda solo se limpia cuando la acción que la envió terminó bien. */
export function clearedQuery(query: string, success: boolean): string {
  return success ? '' : query;
}
