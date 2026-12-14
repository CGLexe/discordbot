/** Avisos efímeros compartidos por toda la app (una sola instancia). */
export type ToastTone = 'info' | 'success' | 'error';

export type ToastAction = { label: string; run: () => void };

export type ToastItem = {
  id: number;
  message: string;
  tone: ToastTone;
  action?: ToastAction;
  /** Milisegundos antes de descartarse solo; 0 lo mantiene abierto. */
  duration: number;
};

export const toasts = $state<ToastItem[]>([]);

let nextId = 0;
const timers = new Map<number, ReturnType<typeof setTimeout>>();

/** Muestra un aviso y lo descarta solo pasada `duration` (5 s por defecto). */
export function toast(
  message: string,
  options: { tone?: ToastTone; action?: ToastAction; duration?: number } = {}
): number {
  const id = ++nextId;
  const duration = options.duration ?? 5000;
  toasts.push({ id, message, tone: options.tone ?? 'info', action: options.action, duration });
  if (duration > 0) {
    timers.set(id, setTimeout(() => dismissToast(id), duration));
  }
  return id;
}

/** Descarta un aviso y cancela su temporizador. */
export function dismissToast(id: number): void {
  const timer = timers.get(id);
  if (timer !== undefined) {
    clearTimeout(timer);
    timers.delete(id);
  }
  const index = toasts.findIndex((item) => item.id === id);
  if (index !== -1) toasts.splice(index, 1);
}

/** Ejecuta la acción opcional de un aviso (deshacer) y lo descarta. */
export function runToastAction(id: number): void {
  const item = toasts.find((entry) => entry.id === id);
  if (!item) return;
  item.action?.run();
  dismissToast(id);
}

/** Vacía todos los avisos; se usa al caducar la sesión o en los tests. */
export function dismissAllToasts(): void {
  for (const timer of timers.values()) clearTimeout(timer);
  timers.clear();
  toasts.splice(0, toasts.length);
}
