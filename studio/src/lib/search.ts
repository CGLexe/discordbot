/**
 * Guarda una búsqueda en el historial en memoria de la sesión.
 *
 * Sin duplicados, la más reciente primero y como máximo `limit` entradas.
 */
export function rememberSearch(history: string[], query: string, limit = 5): string[] {
  const trimmed = query.trim();
  if (!trimmed) return history;
  return [trimmed, ...history.filter((item) => item !== trimmed)].slice(0, limit);
}
