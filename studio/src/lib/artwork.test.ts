import { describe, expect, it } from 'vitest';
import { COVER_PALETTE, coverColors, coverInitial, hashString } from './artwork';

describe('hashString', () => {
  it('es estable para la misma cadena', () => {
    expect(hashString('Canción · Artista')).toBe(hashString('Canción · Artista'));
  });

  it('distingue cadenas distintas', () => {
    expect(hashString('uno')).not.toBe(hashString('dos'));
  });

  it('siempre devuelve un entero sin signo', () => {
    for (const value of ['', 'a', '🎵', 'x'.repeat(100)]) {
      const hash = hashString(value);
      expect(Number.isInteger(hash)).toBe(true);
      expect(hash).toBeGreaterThanOrEqual(0);
    }
  });
});

describe('coverColors', () => {
  it('es determinista', () => {
    expect(coverColors('Tema', 'Autor')).toEqual(coverColors('Tema', 'Autor'));
  });

  it('devuelve dos colores distintos de la paleta', () => {
    for (const [title, author] of [['Uno', 'A'], ['Dos', 'B'], ['', '']]) {
      const [first, second] = coverColors(title, author);
      expect(COVER_PALETTE).toContain(first);
      expect(COVER_PALETTE).toContain(second);
      expect(first).not.toBe(second);
    }
  });

  it('varía según el título y el autor', () => {
    const variants = ['A', 'B', 'C'].flatMap((author) =>
      ['Uno', 'Dos'].map((title) => coverColors(title, author).join())
    );
    expect(new Set(variants).size).toBeGreaterThan(1);
  });
});

describe('coverInitial', () => {
  it('usa la primera letra en mayúscula', () => {
    expect(coverInitial('bohemian rhapsody')).toBe('B');
  });

  it('maneja emoji sin partir el surrogate', () => {
    expect(coverInitial('🎵 Canción')).toBe('🎵');
  });

  it('cae a una nota con título vacío', () => {
    expect(coverInitial('   ')).toBe('♪');
  });
});
