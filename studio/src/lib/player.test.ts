import { describe, expect, it } from 'vitest';
import { seekDeltaSeconds } from './player';

describe('seekDeltaSeconds', () => {
  it('nunca apunta al final exacto de la pista', () => {
    const length = 180_000;
    const delta = seekDeltaSeconds(1, length, 0);
    expect(delta).toBe(179);
    expect(delta).toBeLessThan(length / 1000);
  });

  it('acota el destino aunque el clic caiga al 99.99%', () => {
    // 99.99% de 180 s = 179.982 s, que redondearía a 180 (rechazado).
    expect(seekDeltaSeconds(0.9999, 180_000, 0)).toBe(179);
  });

  it('resta la posición mostrada en segundos enteros', () => {
    expect(seekDeltaSeconds(0.5, 180_000, 30_500)).toBe(60);
    expect(seekDeltaSeconds(0, 180_000, 5_000)).toBe(-5);
    expect(seekDeltaSeconds(1, 180_000, 179_000)).toBe(0);
  });

  it('no divide por cero con longitudes desconocidas', () => {
    expect(seekDeltaSeconds(0.5, 0, 1_000)).toBe(0);
  });
});
