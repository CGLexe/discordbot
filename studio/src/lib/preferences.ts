/** Preferencias que sobreviven al cierre de Studio. El token nunca se guarda. */
export type Preferences = { baseUrl: string; clientId: string; userId: string };

/** Current preferences key. */
export const PREFERENCES_KEY = 'discordbot.studio.preferences';
/** Legacy key used before the rename; read once and migrated to the new key. */
export const LEGACY_PREFERENCES_KEY = 'wavemelo.studio.preferences';

type StorageLike = Pick<Storage, 'getItem' | 'setItem'> & {
  removeItem?: Storage['removeItem'];
};

const DEFAULTS: Preferences = { baseUrl: 'http://127.0.0.1:8787', clientId: '', userId: '' };

function browserStorage(): StorageLike | null {
  return typeof localStorage === 'undefined' ? null : localStorage;
}

/** Lee las preferencias guardadas, con valores por defecto si faltan o están rotas. */
export function loadPreferences(storage: StorageLike | null = browserStorage()): Preferences {
  if (!storage) return { ...DEFAULTS };
  try {
    let raw = storage.getItem(PREFERENCES_KEY);
    if (!raw) {
      const legacy = storage.getItem(LEGACY_PREFERENCES_KEY);
      if (legacy) {
        // One-time migration: copy to the new key so later reads use it.
        try {
          storage.setItem(PREFERENCES_KEY, legacy);
          storage.removeItem?.(LEGACY_PREFERENCES_KEY);
        } catch {
          /* si la migración falla, las preferencias legadas se usan igual */
        }
        raw = legacy;
      }
    }
    if (!raw) return { ...DEFAULTS };
    const value = JSON.parse(raw) as Partial<Preferences>;
    return {
      baseUrl: typeof value.baseUrl === 'string' ? value.baseUrl : DEFAULTS.baseUrl,
      clientId: typeof value.clientId === 'string' ? value.clientId : DEFAULTS.clientId,
      userId: typeof value.userId === 'string' ? value.userId : DEFAULTS.userId
    };
  } catch {
    return { ...DEFAULTS };
  }
}

/** Guarda solo baseUrl, clientId y userId: cualquier otro campo se descarta. */
export function savePreferences(prefs: Preferences, storage: StorageLike | null = browserStorage()): void {
  if (!storage) return;
  const safe: Preferences = { baseUrl: prefs.baseUrl, clientId: prefs.clientId, userId: prefs.userId };
  try {
    storage.setItem(PREFERENCES_KEY, JSON.stringify(safe));
  } catch {
    /* localStorage puede estar lleno o deshabilitado */
  }
}
