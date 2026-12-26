/**
 * The call screen's view (layout, pinned and spotlit tile, dismissed share rows) for as long as the call lasts, so
 * leaving the screen and coming back finds it as it was, as in the desktop client. One call at a time: the voice
 * provider drops it when the call ends or is another one. In memory only; no React.
 */
import type { CallView } from './callLayout';

export interface SavedCallView {
  view: CallView;
  dismissed: ReadonlySet<string>;
}

let saved: (SavedCallView & { key: string }) | null = null;

/** `key` is the call's place: a channel id, or `dmPlaceKey(dmGroupId)`. */
export function readCallView(key: string): SavedCallView | null {
  return saved?.key === key ? saved : null;
}

export function saveCallView(key: string, value: SavedCallView): void {
  saved = { key, ...value };
}

/** Drop any view that is not this place's (`null`: you are in no call). */
export function keepCallViewFor(key: string | null): void {
  if (saved && saved.key !== key) saved = null;
}
