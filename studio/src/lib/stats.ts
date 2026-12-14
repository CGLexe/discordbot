/**
 * Lógica pura de la vista de estadísticas: formato del tiempo escuchado y
 * normalización del DTO que devuelve `GET /api/v1/users/{id}/stats`.
 */

/** Reproducciones de un artista tal y como las pinta la vista. */
export type ArtistPlays = { name: string; plays: number };

/** Estadísticas de un usuario ya saneadas. */
export type UserStats = {
  tracksPlayed: number;
  secondsListened: number;
  completed: number;
  skipped: number;
  streak: number;
  topArtists: ArtistPlays[];
};

/** Cuántos artistas muestra la vista como máximo. */
export const TOP_ARTISTS = 5;

/**
 * Formatea segundos escuchados en una etiqueta corta: `45 s`,
 * `12 min 05 s` o `3 h 07 min`.
 *
 * Los valores negativos o no finitos no son tiempo real y se marcan `--`.
 */
export function formatListeningTime(seconds: number): string {
  if (!Number.isFinite(seconds) || seconds < 0) return '--';
  const total = Math.floor(seconds);
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = total % 60;
  if (h > 0) return `${h} h ${String(m).padStart(2, '0')} min`;
  if (m > 0) return `${m} min ${String(s).padStart(2, '0')} s`;
  return `${s} s`;
}

/** Un contador del DTO: números finitos y no negativos, redondeados abajo. */
function count(value: unknown): number {
  return typeof value === 'number' && Number.isFinite(value) && value > 0
    ? Math.floor(value)
    : 0;
}

/** El valor como objeto plano, o uno vacío si no lo es. */
function record(value: unknown): Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value)
    ? (value as Record<string, unknown>)
    : {};
}

/**
 * Sanea el DTO del bot: contadores válidos y artistas con nombre y
 * reproducciones, ordenados de mayor a menor y cortados en {@link TOP_ARTISTS}.
 */
export function normalizeStats(raw: unknown): UserStats {
  const source = record(raw);
  const artists = Array.isArray(source.top_artists) ? source.top_artists : [];
  const topArtists = artists
    .map((entry) => {
      const item = record(entry);
      return {
        name: typeof item.name === 'string' ? item.name.trim() : '',
        plays: count(item.plays)
      };
    })
    .filter((artist) => artist.name !== '' && artist.plays > 0)
    .sort((a, b) => b.plays - a.plays || (a.name < b.name ? -1 : a.name > b.name ? 1 : 0))
    .slice(0, TOP_ARTISTS);
  return {
    tracksPlayed: count(source.tracks_played),
    secondsListened: count(source.seconds_listened),
    completed: count(source.completed),
    skipped: count(source.skipped),
    streak: count(source.streak),
    topArtists
  };
}