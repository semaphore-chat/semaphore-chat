import { ACCENT_NAMES, ACCENT_PRIMARY } from '@semaphore-chat/shared';

/** The named accents, as ready-made colours. */
export const ACCENT_SWATCHES = ACCENT_NAMES.map((name) => ({
  value: ACCENT_PRIMARY[name],
  label: name.charAt(0).toUpperCase() + name.slice(1),
}));
