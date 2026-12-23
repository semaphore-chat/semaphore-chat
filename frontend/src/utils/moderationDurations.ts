/**
 * The lengths a ban or a timeout offers, and their default, shared by the classic dialogs and the new design's (the
 * native client's `BAN_PRESETS_SECONDS` / `TIMEOUT_PRESETS_SECONDS`).
 */
export interface DurationOption {
  label: string;
  /** Seconds. */
  value: number;
}

export const TIMEOUT_DURATIONS: readonly DurationOption[] = [
  { label: '60 seconds', value: 60 },
  { label: '5 minutes', value: 5 * 60 },
  { label: '10 minutes', value: 10 * 60 },
  { label: '1 hour', value: 60 * 60 },
  { label: '1 day', value: 24 * 60 * 60 },
  { label: '1 week', value: 7 * 24 * 60 * 60 },
];

export const DEFAULT_TIMEOUT_SECONDS = 10 * 60;

/** A temporary ban's lengths; permanent is its own choice. */
export const BAN_DURATIONS: readonly DurationOption[] = [
  { label: '1 hour', value: 60 * 60 },
  { label: '1 day', value: 24 * 60 * 60 },
  { label: '1 week', value: 7 * 24 * 60 * 60 },
  { label: '1 month', value: 30 * 24 * 60 * 60 },
];

export const DEFAULT_BAN_SECONDS = 24 * 60 * 60;
