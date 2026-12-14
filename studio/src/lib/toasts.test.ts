import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { dismissAllToasts, dismissToast, runToastAction, toast, toasts } from './toasts.svelte';

beforeEach(() => {
  vi.useFakeTimers();
  dismissAllToasts();
});

afterEach(() => {
  dismissAllToasts();
  vi.useRealTimers();
});

describe('toasts', () => {
  it('se descarta solo al cumplirse la duración', () => {
    toast('Guardado', { duration: 1000 });
    expect(toasts).toHaveLength(1);
    vi.advanceTimersByTime(999);
    expect(toasts).toHaveLength(1);
    vi.advanceTimersByTime(1);
    expect(toasts).toHaveLength(0);
  });

  it('dismissToast cancela el temporizador pendiente', () => {
    const id = toast('Guardado', { duration: 1000 });
    dismissToast(id);
    expect(toasts).toHaveLength(0);
    vi.advanceTimersByTime(1000);
    expect(toasts).toHaveLength(0);
  });

  it('la acción opcional se ejecuta y cierra el aviso', () => {
    const run = vi.fn();
    const id = toast('Pista quitada', { tone: 'success', action: { label: 'Deshacer', run } });
    runToastAction(id);
    expect(run).toHaveBeenCalledOnce();
    expect(toasts).toHaveLength(0);
  });

  it('duration 0 mantiene el aviso abierto', () => {
    toast('Persistente', { duration: 0 });
    vi.advanceTimersByTime(60_000);
    expect(toasts).toHaveLength(1);
  });
});
