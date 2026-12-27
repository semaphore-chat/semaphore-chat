import { e2ee } from '@semaphore-chat/shared';

/** The longest encrypted message (49,091 bytes), in base64url. */
export const MAX_SEALED_MESSAGE_CHARS = 65455;

/** The encrypted part of a reaction, without its tag, is at most this many bytes. */
export const MAX_SEALED_REACTION_CONTENT = 8192;
export const MAX_SEALED_REACTION_BYTES =
  e2ee.MESSAGE_HEAD +
  MAX_SEALED_REACTION_CONTENT +
  e2ee.MESSAGE_TAG +
  e2ee.MESSAGE_SIGNATURE;
/** The longest encrypted reaction (8,387 bytes), in base64url. */
export const MAX_SEALED_REACTION_CHARS = Math.ceil(
  (MAX_SEALED_REACTION_BYTES * 4) / 3,
);

/** What an app that can't open an encrypted message shows in its place. */
export const SEALED_STAND_IN = 'Update Semaphore Chat to read this';

/** All a notification says about an encrypted message. */
export const SEALED_NOTIFICATION_TEXT = 'New encrypted message';
