/**
 * Hears every `popstate` before the router does, so the system Back (kit `useSystemBack`) can hide its own steps
 * between history entries from it.
 *
 * Only the order of registration gives that in every browser. `popstate` is dispatched at the window itself, and
 * Chrome runs the window's own listeners in the order they were added, capture ones included (the DOM standard, and
 * jsdom, run capture ones first). The router adds its listener as it first mounts, long before the Lounge chunk that
 * holds the system Back has loaded. So `main.tsx` calls `installFirstPopState` before the first render, and the
 * system Back subscribes here whenever it mounts.
 *
 * No imports: this is in the entry chunk.
 */
type Listener = (event: PopStateEvent) => void;

const listeners = new Set<Listener>();

function relay(event: PopStateEvent): void {
  for (const listener of [...listeners]) listener(event);
}

/** Takes the first place among the window's `popstate` listeners. Adding it again changes nothing. */
export function installFirstPopState(win: Window = window): void {
  win.addEventListener('popstate', relay, true);
}

/** Calls `listener` on every `popstate`, before the router if `installFirstPopState` ran before it mounted. */
export function onFirstPopState(win: Window, listener: Listener): () => void {
  installFirstPopState(win);
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}
