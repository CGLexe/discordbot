import { describe, expect, it } from 'vitest';
import { formatListeningTime, normalizeStats } from './stats';

describe('formatListeningTime', () => {
  it('usa segundos, minutos y horas según el tamaño', () => {
    expect(formatListeningTime(0)).toBe('0 s');
    expect(formatListeningTime(45)).toBe('45 s');
    expect(formatListeningTime(65)).toBe('1 min 05 s');
    expect(formatListeningTime(3_600)).toBe('1 h 00 min');
    expect(formatListeningTime(11_285)).toBe('3 h 08 min');
  });

  it('descarta valores que no son tiempo real', () => {
    expect(formatListeningTime(-1)).toBe('--');
    expect(formatListeningTime(Number.NaN)).toBe('--');
    expect(formatListeningTime(Number.POSITIVE_INFINITY)).toBe('--');
  });
});

describe('normalizeStats', () => {
  it('mapea el DTO del bot', () => {
    expect(
      normalizeStats({
        tracks_played: 12,
        seconds_listened: 3_400,
        completed: 9,
        skipped: 3,
        streak: 2,
        top_artists: [{ name: 'Alfa', plays: 4 }]
      })
    ).toEqual({
      tracksPlayed: 12,
      secondsListened: 3_400,
      completed: 9,
      skipped: 3,
      streak: 2,
      topArtists: [{ name: 'Alfa', plays: 4 }]
    });
  });

  it('ordena los artistas, descarta los inválidos y corta en cinco', () => {
    const stats = normalizeStats({
      top_artists: [
        { name: 'Cinco', plays: 1 },
        { name: 'Uno', plays: 5 },
        { name: '', plays: 9 },
        { name: 'Cero', plays: 0 },
        { name: 7, plays: 3 },
        { name: 'Empate B', plays: 2 },
        { name: 'Empate A', plays: 2 },
        { name: 'Dos', plays: 4 },
        { name: 'Tres', plays: 3 },
        { name: 'Cuatro', plays: 2 }
      ]
    });
    expect(stats.topArtists.map((artist) => artist.name)).toEqual([
      'Uno',
      'Dos',
      'Tres',
      'Cuatro',
      'Empate A'
    ]);
  });

  it('responde ceros ante un DTO ausente o corrupto', () => {
    const empty = {
      tracksPlayed: 0,
      secondsListened: 0,
      completed: 0,
      skipped: 0,
      streak: 0,
      topArtists: []
    };
    expect(normalizeStats(null)).toEqual(empty);
    expect(normalizeStats('roto')).toEqual(empty);
    expect(normalizeStats({ tracks_played: -3, seconds_listened: 'mucho', top_artists: 'x' })).toEqual(empty);
  });
});