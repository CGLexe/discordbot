/** Pestañas del panel, en el orden de los atajos 1-5. */
export const TABS = ['player', 'settings', 'history', 'playlists', 'stats'] as const;
export type Tab = (typeof TABS)[number];

/** Pestaña a la que llevan las flechas, Home y End dentro del tablist. */
export function nextTab(current: Tab, key: string): Tab | null {
  const index = TABS.indexOf(current);
  if (key === 'ArrowRight') return TABS[(index + 1) % TABS.length];
  if (key === 'ArrowLeft') return TABS[(index - 1 + TABS.length) % TABS.length];
  if (key === 'Home') return TABS[0];
  if (key === 'End') return TABS[TABS.length - 1];
  return null;
}

/** Acción de teclado reconocida por la app. */
export type Shortcut =
  | 'toggle'
  | 'seek-back'
  | 'seek-forward'
  | 'volume-up'
  | 'volume-down'
  | 'tab-player'
  | 'tab-settings'
  | 'tab-history'
  | 'tab-playlists'
  | 'tab-stats'
  | 'search'
  | 'palette'
  | 'escape';

type Modifiers = { ctrl?: boolean; meta?: boolean; alt?: boolean; editing?: boolean };

/**
 * Traduce una tecla a una acción.
 *
 * `editing` es true cuando el foco está en un campo o control: ahí las teclas
 * normales pertenecen al control, pero Ctrl/Cmd+K y Escape siguen funcionando.
 */
export function shortcut(key: string, modifiers: Modifiers = {}): Shortcut | null {
  if (modifiers.alt) return null;
  const lower = key.toLowerCase();
  if ((modifiers.ctrl || modifiers.meta) && lower === 'k') return 'palette';
  if (modifiers.ctrl || modifiers.meta) return null;
  if (key === 'Escape') return 'escape';
  if (modifiers.editing) return null;
  switch (key) {
    case ' ':
    case 'Spacebar':
      return 'toggle';
    case 'ArrowLeft':
      return 'seek-back';
    case 'ArrowRight':
      return 'seek-forward';
    case 'ArrowUp':
      return 'volume-up';
    case 'ArrowDown':
      return 'volume-down';
    case '/':
      return 'search';
    case '1':
      return 'tab-player';
    case '2':
      return 'tab-settings';
    case '3':
      return 'tab-history';
    case '4':
      return 'tab-playlists';
    case '5':
      return 'tab-stats';
    default:
      return null;
  }
}
