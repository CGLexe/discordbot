import { describe, expect, it } from 'vitest';
import {
  LEGACY_PREFERENCES_KEY,
  loadPreferences,
  PREFERENCES_KEY,
  savePreferences,
  type Preferences
} from './preferences';

function memoryStorage(): Pick<Storage, 'getItem' | 'setItem' | 'removeItem'> & { data: Map<string, string> } {
  const data = new Map<string, string>();
  return {
    data,
    getItem: (key) => data.get(key) ?? null,
    setItem: (key, value) => { data.set(key, value); },
    removeItem: (key) => { data.delete(key); }
  };
}

describe('preferencias', () => {
  it('devuelve los valores por defecto sin nada guardado', () => {
    expect(loadPreferences(memoryStorage())).toEqual({
      baseUrl: 'http://127.0.0.1:8787', clientId: '', userId: ''
    });
  });

  it('guarda y recupera baseUrl, clientId y userId', () => {
    const storage = memoryStorage();
    savePreferences({ baseUrl: 'http://192.168.1.5:8787', clientId: '123', userId: '42' }, storage);
    expect(loadPreferences(storage)).toEqual({ baseUrl: 'http://192.168.1.5:8787', clientId: '123', userId: '42' });
  });

  it('nunca persiste el token', () => {
    const storage = memoryStorage();
    const withToken = { baseUrl: 'http://x', clientId: '1', userId: '2', token: 'super-secreto' } as Preferences;
    savePreferences(withToken, storage);
    const raw = storage.getItem(PREFERENCES_KEY) ?? '';
    expect(raw).not.toContain('super-secreto');
    expect(JSON.parse(raw)).not.toHaveProperty('token');
  });

  it('migra las preferencias guardadas con la clave legada', () => {
    const storage = memoryStorage();
    storage.setItem(
      LEGACY_PREFERENCES_KEY,
      JSON.stringify({ baseUrl: 'http://192.168.1.5:8787', clientId: '123', userId: '42' })
    );
    expect(loadPreferences(storage)).toEqual({
      baseUrl: 'http://192.168.1.5:8787', clientId: '123', userId: '42'
    });
    expect(storage.getItem(PREFERENCES_KEY)).toContain('192.168.1.5:8787');
    expect(storage.getItem(LEGACY_PREFERENCES_KEY)).toBeNull();
  });

  it('ignora JSON roto o campos con tipo incorrecto', () => {
    const broken = memoryStorage();
    broken.setItem(PREFERENCES_KEY, '{no es json');
    expect(loadPreferences(broken).baseUrl).toBe('http://127.0.0.1:8787');

    const wrong = memoryStorage();
    wrong.setItem(PREFERENCES_KEY, JSON.stringify({ baseUrl: 7, clientId: 'ok', userId: null }));
    expect(loadPreferences(wrong)).toEqual({ baseUrl: 'http://127.0.0.1:8787', clientId: 'ok', userId: '' });
  });
});
