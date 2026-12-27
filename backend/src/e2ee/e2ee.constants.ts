/** Limits and statuses of the encrypted-DM device API. */

export const E2EE_MAX_ENTRIES = 1024;
export const E2EE_MAX_ENTRY_BYTES = 2320;
export const E2EE_MAX_ENTRY_B64_LENGTH = Math.ceil(
  (E2EE_MAX_ENTRY_BYTES * 4) / 3,
);
export const E2EE_MAX_BATCH_ENTRIES = 200;
export const E2EE_MAX_LIST_BYTES = E2EE_MAX_ENTRIES * E2EE_MAX_ENTRY_BYTES;
export const E2EE_MAX_LIST_B64_LENGTH = Math.ceil(
  (E2EE_MAX_LIST_BYTES * 4) / 3,
);
export const E2EE_GENERATION_AHEAD_SECONDS = 24 * 60 * 60;
export const E2EE_MAX_USERS = 100;

export const E2EE_DEVICE_STATUSES = [
  'waiting',
  'listed',
  'removed',
  'replaced',
] as const;
export type EeDeviceStatusValue = (typeof E2EE_DEVICE_STATUSES)[number];
