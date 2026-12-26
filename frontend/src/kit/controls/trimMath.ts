/** The rules of the trim timeline, as the desktop client's `replay/model.rs` has them. All times are whole seconds. */

export type TrimHandle = 'start' | 'end';

/** The shortest selection, in seconds. */
export const MIN_TRIM = 1;

export interface TrimValues {
  max: number;
  start: number;
  end: number;
}

/** A handle moved to `seconds`: kept inside the buffer and `MIN_TRIM` from the other. */
export function moveHandle({ max, start, end }: TrimValues, handle: TrimHandle, seconds: number): number {
  return handle === 'start'
    ? Math.max(0, Math.min(seconds, end - MIN_TRIM))
    : Math.min(max, Math.max(seconds, start + MIN_TRIM));
}

/** The handle a press within `reach` px of its centre grabs (the nearer one), or none. `x` is from the track's left. */
export function handleAt({ max, start, end }: TrimValues, x: number, width: number, reach: number): TrimHandle | null {
  if (width <= 0 || max <= 0) return null;
  const startX = (start / max) * width;
  const toStart = Math.abs(startX - x);
  const toEnd = Math.abs((end / max) * width - x);
  const [handle, near]: [TrimHandle, number] =
    toStart < toEnd || (toStart === toEnd && x <= startX) ? ['start', toStart] : ['end', toEnd];
  return near <= reach ? handle : null;
}

/** The handle a press at `seconds` moves: start left of the range, end right of it, the nearer one inside. */
export function nearestHandle({ start, end }: TrimValues, seconds: number): TrimHandle {
  if (seconds <= start) return 'start';
  if (seconds >= end) return 'end';
  return seconds - start <= end - seconds ? 'start' : 'end';
}

/** The labelled seconds: every 30 s (60 s past 5 minutes), spaced further when that is more than `most` labels. */
export function rulerMarks(max: number, most: number): number[] {
  const first = max > 300 ? 60 : 30;
  const every =
    [first, 60, 120, 300, 600].filter((s) => s >= first).find((s) => Math.floor(max / s) < Math.max(most, 2)) ?? 600;
  return Array.from({ length: Math.floor(max / every) + 1 }, (_, i) => i * every);
}
