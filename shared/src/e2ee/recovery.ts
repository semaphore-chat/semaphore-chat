/**
 * The recovery key format: 16 random bytes `r`, shown as `r ‖ check` in
 * Crockford base32 as 8 groups of 4 with dashes. Reading and showing need no
 * secret keys; deriving the sign and seal keys is in the crypto half.
 */
import { concat, copyBytes, equal } from './bytes';
import { hash } from './keys';
import { refused, ReadResult, Refusal } from './refusal';
import { recoveryKeyFromBytes, type RecoveryKey } from './types';

const ALPHABET = '0123456789ABCDEFGHJKMNPQRSTVWXYZ';
const CHARACTERS = 32;
const LEN = 20;

function wrong(step: number): Refusal {
  return refused('damaged', step, 'that is not a recovery key');
}

/** The first 4 bytes of `H(recovery check; r)`. */
export async function recoveryCheck(r: Uint8Array): Promise<Uint8Array> {
  if (r.length !== 16) throw new TypeError('a recovery key is 16 bytes');
  const digest = await hash('recovery check', r);
  return copyBytes(digest.subarray(0, 4));
}

function asciiUpper(c: string): string {
  const code = c.charCodeAt(0);
  if (c.length === 1 && code >= 97 && code <= 122) {
    return String.fromCharCode(code - 32);
  }
  return c;
}

/** Read what a person typed. Never throws on bad text. */
export async function readRecoveryKey(
  typed: string,
): Promise<ReadResult<RecoveryKey>> {
  const bytes = new Uint8Array(LEN);
  let value = 0;
  let bits = 0;
  let read = 0;
  let at = 0;
  for (const original of typed) {
    if (original === ' ' || original === '-') continue;
    let c = asciiUpper(original);
    if (c === 'O') c = '0';
    else if (c === 'I' || c === 'L') c = '1';
    const five = ALPHABET.indexOf(c);
    if (five < 0) return wrong(1);
    read++;
    if (read > CHARACTERS) return wrong(1);
    value = ((value << 5) | five) & 0x1fff;
    bits += 5;
    if (bits >= 8) {
      bits -= 8;
      bytes[at++] = (value >> bits) & 0xff;
    }
  }
  if (read !== CHARACTERS) return wrong(1);
  const r = copyBytes(bytes.subarray(0, 16));
  const check = bytes.subarray(16, 20);
  const expected = await recoveryCheck(r);
  if (!equal(check, expected)) return wrong(2);
  const key = recoveryKeyFromBytes(r);
  if (key === null) return wrong(1);
  return key;
}

/** What people see: 8 groups of 4, with dashes. */
export async function showRecoveryKey(key: RecoveryKey): Promise<string> {
  if (key.length !== 16) throw new TypeError('a recovery key is 16 bytes');
  const bytes = concat(key, await recoveryCheck(key));
  let out = '';
  let value = 0;
  let bits = 0;
  let written = 0;
  for (const byte of bytes) {
    value = ((value << 8) | byte) & 0x1fff;
    bits += 8;
    while (bits >= 5) {
      bits -= 5;
      if (written > 0 && written % 4 === 0) out += '-';
      out += ALPHABET[(value >> bits) & 31];
      written++;
    }
  }
  return out;
}
