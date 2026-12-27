/** Limits and statuses of the encrypted-DM device API. */

export const E2EE_MAX_ENTRY_BYTES = 2320;
export const E2EE_MAX_ENTRY_B64_LENGTH = Math.ceil(
  (E2EE_MAX_ENTRY_BYTES * 4) / 3,
);
export const E2EE_MAX_BATCH_ENTRIES = 200;
/** The most a request with a whole list may be: POST /e2ee/lists only. */
export const E2EE_MAX_LIST_REQUEST_BYTES = 512 * 1024;
/** Waiting devices a person may have. */
export const E2EE_MAX_WAITING_DEVICES = 20;
export const E2EE_GENERATION_AHEAD_SECONDS = 24 * 60 * 60;
/**
 * A person can store no further older list, or make a stored one longer, once
 * they have this many lists or their lists would together pass
 * E2EE_MAX_ALL_LISTS_BYTES. The count limits new lists only; starting over
 * always works.
 */
export const E2EE_MAX_LISTS = 50;
export const E2EE_MAX_ALL_LISTS_BYTES = 1024 * 1024;
export const E2EE_MAX_USERS = 100;

/** A sealed key: suite 1 || enc 32 || ciphertext 48. */
export const E2EE_SEALED_KEY_BYTES = 81;
export const E2EE_SEALED_KEY_B64_LENGTH = 108;
/** A key ref: 32-byte hash, base64url without padding. */
export const E2EE_KEY_REF_B64_LENGTH = 43;
/** Header with two members and the largest extension. */
export const E2EE_MAX_HEADER_BYTES = 298 + 2048;
export const E2EE_MAX_HEADER_B64_LENGTH = Math.ceil(
  (E2EE_MAX_HEADER_BYTES * 4) / 3,
);
/** Largest handover note: 194 bytes overhead and 60,000 bytes of JSON. */
export const E2EE_MAX_NOTE_BYTES = 194 + 60000;
export const E2EE_MAX_NOTE_B64_LENGTH = Math.ceil(
  (E2EE_MAX_NOTE_BYTES * 4) / 3,
);
export const E2EE_MAX_KEY_REFS = 100;
export const E2EE_MAX_KEY_SEALS = 300;
export const E2EE_MAX_MISSING_KEYS = 300;
/** New sending keys of one device in one DM, in 24 hours. */
export const E2EE_MAX_NEW_KEYS_PER_DAY = 100;
/** At most 10 app devices and 1 recovery key per person. */
export const E2EE_MAX_SEALS_PER_KEY = 22;

export const E2EE_DEVICE_STATUSES = [
  'waiting',
  'listed',
  'removed',
  'replaced',
] as const;
export type EeDeviceStatusValue = (typeof E2EE_DEVICE_STATUSES)[number];

/** The `role` of an app device (2 is a recovery key). */
export const E2EE_APP_ROLE = 1;

/** Records one person can have signed and stored for a DM, in 24 hours. */
export const E2EE_MAX_CHANGES_PER_DAY = 20;
/** Past this record number a DM takes no more "off". */
export const E2EE_LAST_OFF_NUMBER = 900;
/** The most records of one DM; so a chat that runs out ends encrypted. */
export const E2EE_MAX_RECORDS = 1000;
/** Records in one request. */
export const E2EE_MAX_RECORDS_PER_REQUEST = 200;
/** How recently an app device must have been used for a chat's first "on". */
export const E2EE_READY_WITHIN_DAYS = 14;
/** A sending key no message uses is deleted after this many days. */
export const E2EE_UNUSED_KEY_DAYS = 2;

/** The `kind` byte of the two records the server takes. */
export const E2EE_RECORD_ON = 1;
export const E2EE_RECORD_OFF = 2;
