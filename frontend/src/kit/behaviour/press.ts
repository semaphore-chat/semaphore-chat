import { tokens } from '../../theme/generated/tokens';

/** The timings of asking for a row's actions, shared by MessageRow and ListRow. */
export const LONG_PRESS_MS = 500;
/** A finger that moves further than this before the long press fires is scrolling, not pressing. */
export const LONG_PRESS_SLOP = tokens.space.sm;
/** A context menu this soon after the keyboard asked for the actions is the browser's echo of the same request. */
export const KEY_ECHO_MS = 1000;
/**
 * After a fired long press is released, a click this soon is its ghost (iOS) and is swallowed. Later, a press is a
 * press again: Android raises no ghost click, and a keyboard press or a screen reader's menu must not be eaten.
 */
export const GHOST_CLICK_MS = 400;

/** The controls inside a row whose presses are their own, not the row's. */
export const NESTED_CONTROL = 'a, button, input, textarea, select, [role="button"], [contenteditable]:not([contenteditable="false"])';

/** Whether `target` is inside an element matching `selector` that is inside `row` (not the row itself). */
export function within(target: EventTarget | null, row: Element, selector: string): boolean {
  if (!(target instanceof Element)) return false;
  const hit = target.closest(selector);
  return hit !== null && hit !== row && row.contains(hit);
}
