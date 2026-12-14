import { describe, expect, it } from 'vitest';
import { filterPalette, nextFocusIndex, normalize, type PaletteItem } from './palette';

const items: PaletteItem[] = [
  { id: 'play', label: 'Reproducir la búsqueda', keywords: ['play', 'musica'] },
  { id: 'enqueue', label: 'Encolar la búsqueda', keywords: ['queue'] },
  { id: 'disconnect', label: 'Desconectar', keywords: ['salir'] },
  { id: 'connect', label: 'Conectar' },
  { id: 'settings', label: 'Ir a Ajustes', keywords: ['configuracion'] },
  { id: 'guild', label: 'Cambiar de servidor', keywords: ['guild'] }
];

describe('normalize', () => {
  it('pasa a minúsculas y quita acentos', () => {
    expect(normalize('  Sintonizar Emisora ')).toBe('sintonizar emisora');
    expect(normalize('Canción')).toBe('cancion');
  });
});

describe('filterPalette', () => {
  it('sin consulta devuelve el orden original y respeta el límite', () => {
    expect(filterPalette(items, '')).toEqual(items);
    expect(filterPalette(items, '', 2)).toEqual(items.slice(0, 2));
  });

  it('filtra lo que no coincide', () => {
    expect(filterPalette(items, 'zzz')).toEqual([]);
    expect(filterPalette(items, 'cola').map((item) => item.id)).toEqual(['enqueue']);
  });

  it('ignora acentos y mayúsculas', () => {
    const accented: PaletteItem[] = [{ id: 'song', label: 'Canción actual' }];
    expect(filterPalette(accented, 'CANCION').map((item) => item.id)).toEqual(['song']);
    expect(filterPalette(items, 'busqueda').map((item) => item.id)).toEqual(['play', 'enqueue']);
  });

  it('ordena prefijo > palabra > subcadena', () => {
    const ordered: PaletteItem[] = [
      { id: 'substring', label: 'Desconectar' },
      { id: 'word', label: 'Ir a Conectar' },
      { id: 'prefix', label: 'Conectar ya' }
    ];
    expect(filterPalette(ordered, 'con').map((item) => item.id)).toEqual(['prefix', 'word', 'substring']);
  });

  it('encuentra por keyword aunque la etiqueta no lo contenga', () => {
    expect(filterPalette(items, 'configuracion').map((item) => item.id)).toEqual(['settings']);
    expect(filterPalette(items, 'guild')[0]?.id).toBe('guild');
  });

  it('mantiene el orden original en empates', () => {
    const tied: PaletteItem[] = [
      { id: 'a', label: 'Algo uno' },
      { id: 'b', label: 'Algo dos' }
    ];
    expect(filterPalette(tied, 'algo').map((item) => item.id)).toEqual(['a', 'b']);
  });
});

describe('nextFocusIndex', () => {
  it('avanza y retrocede con vuelta completa', () => {
    expect(nextFocusIndex(0, 3, false)).toBe(1);
    expect(nextFocusIndex(2, 3, false)).toBe(0);
    expect(nextFocusIndex(0, 3, true)).toBe(2);
    expect(nextFocusIndex(2, 3, true)).toBe(1);
  });

  it('con un solo elemento siempre devuelve 0', () => {
    expect(nextFocusIndex(0, 1, false)).toBe(0);
    expect(nextFocusIndex(0, 1, true)).toBe(0);
  });

  it('sin elementos devuelve -1 y un índice fuera de rango entra por un extremo', () => {
    expect(nextFocusIndex(0, 0, false)).toBe(-1);
    expect(nextFocusIndex(-1, 3, false)).toBe(0);
    expect(nextFocusIndex(-1, 3, true)).toBe(2);
    expect(nextFocusIndex(9, 3, false)).toBe(0);
  });
});
