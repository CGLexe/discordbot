import { describe, expect, it } from 'vitest';
import { rememberSearch } from './search';

describe('rememberSearch', () => {
  it('añade la búsqueda más reciente primero', () => {
    expect(rememberSearch(['a'], 'b')).toEqual(['b', 'a']);
  });

  it('no duplica: mueve la repetida al frente', () => {
    expect(rememberSearch(['b', 'a'], 'a')).toEqual(['a', 'b']);
  });

  it('conserva solo las últimas 5', () => {
    let history: string[] = [];
    for (const item of ['1', '2', '3', '4', '5', '6']) history = rememberSearch(history, item);
    expect(history).toEqual(['6', '5', '4', '3', '2']);
  });

  it('ignora búsquedas vacías o en blanco', () => {
    const history = ['a'];
    expect(rememberSearch(history, '   ')).toBe(history);
    expect(rememberSearch(history, '')).toBe(history);
  });
});
