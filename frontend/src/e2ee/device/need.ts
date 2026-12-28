/**
 * Whether DMs go through the engine here. `none`: the server has encrypted chats off and this
 * browser keeps nothing of the user. `unknown`: neither is known yet, and nothing is sent.
 *
 * Imports nothing: the tests' setup file sets the default, and what it imports can't be mocked.
 */
export type E2eeNeed = 'unknown' | 'none' | 'engine';

let need: E2eeNeed = 'unknown';
let needDefault: E2eeNeed = 'unknown';
let listener: (() => void) | null = null;

export function onE2eeNeed(changed: () => void): void {
  listener = changed;
}

export function setE2eeNeed(next: E2eeNeed): void {
  if (need === next) return;
  need = next;
  listener?.();
}

export const getE2eeNeed = (): E2eeNeed => need;

/** For tests and stories, which mount no `useE2eeEngine`: what holds until one says. */
export function setE2eeNeedDefault(next: E2eeNeed): void {
  needDefault = next;
  setE2eeNeed(next);
}

export const resetE2eeNeed = (): void => setE2eeNeed(needDefault);
