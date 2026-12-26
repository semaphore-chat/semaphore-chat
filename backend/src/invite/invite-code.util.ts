import { randomBytes } from 'crypto';

/**
 * A random invite code: `length` URL-safe base64 characters (72 bits at the
 * default 12). Callers that create invites must still check for collisions.
 */
export function generateInviteCode(length = 12): string {
  return randomBytes(length).toString('base64url').slice(0, length);
}

/**
 * False for text no invite code can be: the database refuses a zero byte, so a
 * code with a control character is answered as unknown without asking it.
 */
export function isPossibleInviteCode(code: string): boolean {
  return !/\p{Cc}/u.test(code);
}
