/**
 * A sealed key's outer checks: `suite 1 ‖ enc 32 ‖ ciphertext 48`, 81 bytes.
 * The one-time key rule of step 2 and the size need no secret.
 */
import { concat, copyBytes } from './bytes';
import { checkSealKey } from './keys';
import { refused, ReadResult } from './refusal';

export const SEAL_SUITE = 1;
export const SEALED_KEY_LEN = 81;

export interface SealOuter {
  readonly suite: 1;
  readonly enc: Uint8Array;
  readonly ciphertext: Uint8Array;
}

/** Steps 1 and 2 of the sealed key reader. */
export function readSealOuter(bytes: Uint8Array): ReadResult<SealOuter> {
  const data = copyBytes(bytes);
  if (data.length === 0) return refused('damaged', 1, 'wrong size');
  if (data[0] !== SEAL_SUITE) {
    return refused('tooNew', 1, `unknown suite ${data[0]}`);
  }
  if (data.length !== SEALED_KEY_LEN) {
    return refused('damaged', 1, 'wrong size');
  }
  const enc = copyBytes(data.subarray(1, 33));
  const check = checkSealKey(enc);
  if (!check.ok) {
    return refused('damaged', 2, `one-time key: ${check.reason}`);
  }
  return {
    suite: SEAL_SUITE,
    enc,
    ciphertext: copyBytes(data.subarray(33)),
  };
}

/** Build the 81 bytes from the suite, `enc` and ciphertext. */
export function encodeSeal(enc: Uint8Array, ciphertext: Uint8Array): Uint8Array {
  if (enc.length !== 32) throw new RangeError('enc is 32 bytes');
  return concat(new Uint8Array([SEAL_SUITE]), enc, ciphertext);
}
