import { describe, expect, it } from 'vitest';
import { nextTab, shortcut } from './shortcuts';

describe('shortcut', () => {
  it('mapea las teclas de reproducción', () => {
    expect(shortcut(' ')).toBe('toggle');
    expect(shortcut('ArrowLeft')).toBe('seek-back');
    expect(shortcut('ArrowRight')).toBe('seek-forward');
    expect(shortcut('ArrowUp')).toBe('volume-up');
    expect(shortcut('ArrowDown')).toBe('volume-down');
  });

  it('mapea las pestañas 1-5', () => {
    expect(shortcut('1')).toBe('tab-player');
    expect(shortcut('2')).toBe('tab-settings');
    expect(shortcut('3')).toBe('tab-history');
    expect(shortcut('4')).toBe('tab-playlists');
    expect(shortcut('5')).toBe('tab-stats');
  });

  it('abre la búsqueda con / y el palette con Ctrl/Cmd+K', () => {
    expect(shortcut('/')).toBe('search');
    expect(shortcut('k', { ctrl: true })).toBe('palette');
    expect(shortcut('K', { meta: true })).toBe('palette');
  });

  it('respeta la escritura en campos', () => {
    expect(shortcut(' ', { editing: true })).toBeNull();
    expect(shortcut('ArrowLeft', { editing: true })).toBeNull();
    expect(shortcut('2', { editing: true })).toBeNull();
    expect(shortcut('/', { editing: true })).toBeNull();
    // Escape y Ctrl+K siguen funcionando mientras se escribe.
    expect(shortcut('Escape', { editing: true })).toBe('escape');
    expect(shortcut('k', { ctrl: true, editing: true })).toBe('palette');
  });

  it('ignora combinaciones con Alt y teclas desconocidas', () => {
    expect(shortcut(' ', { alt: true })).toBeNull();
    expect(shortcut('x')).toBeNull();
    expect(shortcut('k', { ctrl: true, alt: true })).toBeNull();
  });
});

describe('nextTab', () => {
  it('rota con las flechas en ambos sentidos', () => {
    expect(nextTab('player', 'ArrowRight')).toBe('settings');
    expect(nextTab('playlists', 'ArrowRight')).toBe('stats');
    expect(nextTab('player', 'ArrowLeft')).toBe('stats');
    expect(nextTab('history', 'ArrowLeft')).toBe('settings');
  });

  it('salta al principio y al final con Home y End', () => {
    expect(nextTab('history', 'Home')).toBe('player');
    expect(nextTab('settings', 'End')).toBe('stats');
  });

  it('ignora otras teclas', () => {
    expect(nextTab('player', 'Enter')).toBeNull();
  });
});
