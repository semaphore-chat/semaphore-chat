/** Whether the primary pointer is coarse (a finger), following changes. False where `matchMedia` is missing. */
import { useSyncExternalStore } from 'react';

const QUERY = '(pointer: coarse)';
const supported = (): boolean => typeof window !== 'undefined' && typeof window.matchMedia === 'function';

function subscribe(onChange: () => void): () => void {
  if (!supported()) return () => {};
  const list = window.matchMedia(QUERY);
  list.addEventListener('change', onChange);
  return () => list.removeEventListener('change', onChange);
}

const read = (): boolean => supported() && window.matchMedia(QUERY).matches;

export function useCoarsePointer(): boolean {
  return useSyncExternalStore(subscribe, read, () => false);
}
