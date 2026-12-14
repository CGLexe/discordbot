/** Operación en curso (una sola a la vez), o null si no hay ninguna. */
export type PendingOperation = string | null;

/** Reclama `operation`; devuelve null si ya hay otra operación en curso. */
export function startOperation(pending: PendingOperation, operation: string): PendingOperation | null {
  return pending === null ? operation : null;
}

/** Libera `operation` solo si sigue siendo la operación en curso. */
export function finishOperation(pending: PendingOperation, operation: string): PendingOperation {
  return pending === operation ? null : pending;
}
