/**
 * The note a scanned-in device sends with its sign-in:
 * `version 1 ‖ suite 1 ‖ sign key 32 ‖ seal key 32`, 66 bytes, 88 characters
 * in base64url. Nothing signs it; a refused note is ignored.
 */
import { base64UrlToBytes, bytesToBase64Url, copyBytes } from './bytes';
import { checkSealKey, checkSignKey } from './keys';
import { refused, ReadResult } from './refusal';
import type { SealKey, SignKey } from './types';

const VERSION = 1;
const SUITE = 1;
const LEN = 66;

export interface DeviceNote {
  readonly sign: SignKey;
  readonly seal: SealKey;
}

/** Read the 66 bytes of a device note. */
export function readDeviceNote(bytes: Uint8Array): ReadResult<DeviceNote> {
  const data = copyBytes(bytes);
  if (data.length === 0) return refused('damaged', 1, 'wrong size');
  if (data[0] !== VERSION) {
    return refused('tooNew', 1, `unknown version ${data[0]}`);
  }
  if (data.length !== LEN) return refused('damaged', 1, 'wrong size');
  if (data[1] !== SUITE) {
    return refused('tooNew', 1, `unknown suite ${data[1]}`);
  }
  const sign = checkSignKey(data.subarray(2, 34));
  if (!sign.ok) return refused('damaged', 2, `sign key: ${sign.reason}`);
  const seal = checkSealKey(data.subarray(34, 66));
  if (!seal.ok) return refused('damaged', 2, `seal key: ${seal.reason}`);
  return {
    sign: copyBytes(sign.key) as SignKey,
    seal: copyBytes(seal.key) as SealKey,
  };
}

/** Read the base64url text of a device note. */
export function readDeviceNoteText(text: string): ReadResult<DeviceNote> {
  const bytes = base64UrlToBytes(text);
  if (bytes === null) return refused('damaged', 1, 'not base64url');
  return readDeviceNote(bytes);
}

/** The 66 bytes of a device note. */
export function deviceNoteBytes(note: DeviceNote): Uint8Array {
  const sign = checkSignKey(note.sign);
  if (!sign.ok) throw new TypeError(`sign key: ${sign.reason}`);
  const seal = checkSealKey(note.seal);
  if (!seal.ok) throw new TypeError(`seal key: ${seal.reason}`);
  const out = new Uint8Array(LEN);
  out[0] = VERSION;
  out[1] = SUITE;
  out.set(sign.key, 2);
  out.set(seal.key, 34);
  return out;
}

/** The base64url text of a device note, 88 characters. */
export function deviceNoteText(note: DeviceNote): string {
  return bytesToBase64Url(deviceNoteBytes(note));
}
