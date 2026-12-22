/**
 * Whether the dialog of the move to the native app is open (data/nativeMove.ts). On its own, so the session
 * teardown (shell/sessionState.ts) can close it without pulling the notice into the first load.
 */
let open = false;
const listeners = new Set<() => void>();

export function setNativeMoveDialogOpen(next: boolean): void {
  if (next === open) return;
  open = next;
  listeners.forEach((listener) => listener());
}

export function isNativeMoveDialogOpen(): boolean {
  return open;
}

export function subscribeNativeMoveDialog(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}
