/**
 * Delta en segundos para un seek hecho clicando en la barra de progreso.
 *
 * El destino se acota a `floor((lengthMs - 1) / 1000)` porque el bot rechaza
 * un seek exactamente al final de la pista (`validate_seek_target` exige
 * target < length). Después se resta la posición mostrada, en segundos
 * enteros, que es lo que se pinta en la barra.
 */
export function seekDeltaSeconds(fraction: number, lengthMs: number, positionMs: number): number {
  if (!Number.isFinite(lengthMs) || lengthMs <= 0) return 0;
  const clamped = Math.min(1, Math.max(0, fraction));
  const maxTarget = Math.floor((lengthMs - 1) / 1000);
  const target = Math.min(maxTarget, Math.round((clamped * lengthMs) / 1000));
  return target - Math.floor(positionMs / 1000);
}
