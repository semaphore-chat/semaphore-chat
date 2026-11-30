/** How much of the height the call may take: never so little it is a sliver, never so much the chat is gone. */
export const CALL_RATIO_MIN = 0.25;
export const CALL_RATIO_MAX = 0.75;
/** What an arrow key moves the separator by. */
export const CALL_RATIO_STEP = 0.05;
export const CALL_RATIO_DEFAULT = 0.5;


/** A ratio held between the limits (a non-number is the default half). */
export function clampCallRatio(ratio: number): number {
  return Number.isFinite(ratio) ? Math.min(CALL_RATIO_MAX, Math.max(CALL_RATIO_MIN, ratio)) : CALL_RATIO_DEFAULT;
}
