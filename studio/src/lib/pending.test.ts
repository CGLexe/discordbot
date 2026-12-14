import { describe, expect, it } from 'vitest';
import { finishOperation, startOperation } from './pending';

describe('guarda de doble clic', () => {
  it('permite empezar cuando no hay nada en curso', () => {
    expect(startOperation(null, 'save')).toBe('save');
  });

  it('bloquea una segunda operación mientras hay una en curso', () => {
    expect(startOperation('save', 'save')).toBeNull();
    expect(startOperation('save', 'delete:uno')).toBeNull();
  });

  it('libera solo la operación que sigue en curso', () => {
    expect(finishOperation('save', 'save')).toBeNull();
    expect(finishOperation('save', 'delete:uno')).toBe('save');
    expect(finishOperation(null, 'save')).toBeNull();
  });

  it('permite reencolar tras liberar', () => {
    const first = startOperation(null, 'save');
    expect(first).toBe('save');
    expect(startOperation(first, 'save')).toBeNull();
    expect(startOperation(finishOperation(first, 'save'), 'save')).toBe('save');
  });
});
