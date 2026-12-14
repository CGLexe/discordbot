/** Paleta de portadas generadas; colores del tema de Studio. */
export const COVER_PALETTE = [
  '#ff8a3d', '#ffb37a', '#7ddc8f', '#ff7a7a',
  '#8ab4ff', '#c792ea', '#e5c07b', '#56d4dd'
];

/** Hash FNV-1a de 32 bits: estable entre ejecuciones y plataformas. */
export function hashString(value: string): number {
  let hash = 0x811c9dc5;
  for (let index = 0; index < value.length; index += 1) {
    hash ^= value.charCodeAt(index);
    hash = Math.imul(hash, 0x01000193);
  }
  return hash >>> 0;
}

/** Dos colores deterministas de la paleta para una pista (título + autor). */
export function coverColors(title: string, author: string): [string, string] {
  const hash = hashString(title + '\n' + author);
  const first = hash % COVER_PALETTE.length;
  let second = Math.floor(hash / COVER_PALETTE.length) % COVER_PALETTE.length;
  if (second === first) second = (second + 1) % COVER_PALETTE.length;
  return [COVER_PALETTE[first], COVER_PALETTE[second]];
}

/** Inicial de la portada: primer carácter Unicode del título, o una nota. */
export function coverInitial(title: string): string {
  const first = Array.from(title.trim())[0];
  return first ? first.toUpperCase() : '♪';
}
