/** Un comando del palette: lo mínimo para listarlo y buscarlo. */
export type PaletteItem = { id: string; label: string; hint?: string; keywords?: string[] };

/** Un comando ejecutable del palette. */
export type PaletteAction = PaletteItem & { run: () => void };

/** Normaliza para comparar: minúsculas, sin acentos y sin espacios sobrantes. */
export function normalize(value: string): string {
  return value
    .toLowerCase()
    .normalize('NFD')
    .replace(/[\u0300-\u036f]/g, '')
    .trim();
}

/** Puntos de una coincidencia: prefijo (3) > inicio de palabra (2) > subcadena (1). */
function score(text: string, query: string): number {
  const haystack = normalize(text);
  if (!haystack.includes(query)) return 0;
  if (haystack.startsWith(query)) return 3;
  if (haystack.split(/[\s:/-]+/).some((word) => word.startsWith(query))) return 2;
  return 1;
}

/**
 * Filtra y ordena los comandos por relevancia.
 *
 * Sin consulta devuelve el array original (hasta `limit`). Con consulta, la
 * etiqueta pesa el doble que las keywords y los empates conservan el orden
 * original, así que el resultado es estable.
 */
export function filterPalette<T extends PaletteItem>(items: T[], query: string, limit = 8): T[] {
  const needle = normalize(query);
  if (!needle) return items.slice(0, limit);
  return items
    .map((item, index) => {
      const label = score(item.label, needle) * 2;
      const keywords = Math.max(0, ...(item.keywords ?? []).map((keyword) => score(keyword, needle)));
      return { item, index, points: label + keywords };
    })
    .filter((entry) => entry.points > 0)
    .sort((a, b) => b.points - a.points || a.index - b.index)
    .slice(0, limit)
    .map((entry) => entry.item);
}
