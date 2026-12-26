/**
 * Byte encoding and unsigned big-endian integers for the encrypted DM formats
 * (design 2.0). The base64url reader is strict: no padding, no other characters
 * and no leftover bits that are not zero.
 */

const HEX = '0123456789abcdef';
const BASE64URL = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_';

function hexValue(code: number): number {
  if (code >= 48 && code <= 57) return code - 48;
  if (code >= 97 && code <= 102) return code - 87;
  return -1;
}

/** Lowercase hex text to bytes; null for odd lengths or non-hex characters. */
export function hexToBytes(text: string): Uint8Array | null {
  if (typeof text !== 'string' || text.length % 2 !== 0) return null;
  const out = new Uint8Array(text.length / 2);
  for (let i = 0; i < out.length; i++) {
    const high = hexValue(text.charCodeAt(i * 2));
    const low = hexValue(text.charCodeAt(i * 2 + 1));
    if (high < 0 || low < 0) return null;
    out[i] = (high << 4) | low;
  }
  return out;
}

/** Bytes to lowercase hex text. */
export function bytesToHex(bytes: Uint8Array): string {
  const chars = new Array<string>(bytes.length * 2);
  for (let i = 0; i < bytes.length; i++) {
    const byte = bytes[i];
    chars[i * 2] = HEX[byte >> 4];
    chars[i * 2 + 1] = HEX[byte & 0x0f];
  }
  return chars.join('');
}

/** Bytes to base64url without padding. */
export function bytesToBase64Url(bytes: Uint8Array): string {
  let out = '';
  for (let i = 0; i < bytes.length; i += 3) {
    const b0 = bytes[i];
    const b1 = i + 1 < bytes.length ? bytes[i + 1] : 0;
    const b2 = i + 2 < bytes.length ? bytes[i + 2] : 0;
    out += BASE64URL[b0 >> 2];
    out += BASE64URL[((b0 & 0x03) << 4) | (b1 >> 4)];
    if (i + 1 < bytes.length) {
      out += BASE64URL[((b1 & 0x0f) << 2) | (b2 >> 6)];
    }
    if (i + 2 < bytes.length) {
      out += BASE64URL[b2 & 0x3f];
    }
  }
  return out;
}

function base64UrlValue(code: number): number {
  if (code >= 65 && code <= 90) return code - 65;
  if (code >= 97 && code <= 122) return code - 71;
  if (code >= 48 && code <= 57) return code + 4;
  if (code === 45) return 62;
  if (code === 95) return 63;
  return -1;
}

/**
 * Strict base64url without padding. Refuses '=', other characters and
 * non-zero bits left over in the final character.
 */
export function base64UrlToBytes(text: string): Uint8Array | null {
  if (typeof text !== 'string') return null;
  const length = text.length;
  if (length % 4 === 1) return null;
  const outLength = Math.floor(length / 4) * 3 + (length % 4 === 0 ? 0 : length % 4 - 1);
  const out = new Uint8Array(outLength);
  let outPos = 0;
  let accumulator = 0;
  let bits = 0;
  for (let i = 0; i < length; i++) {
    const value = base64UrlValue(text.charCodeAt(i));
    if (value < 0) return null;
    accumulator = (accumulator << 6) | value;
    bits += 6;
    if (bits >= 8) {
      bits -= 8;
      out[outPos++] = (accumulator >> bits) & 0xff;
      accumulator &= bits === 0 ? 0 : (1 << bits) - 1;
    }
  }
  if (bits > 0 && accumulator !== 0) return null;
  return out;
}

/** Unsigned 16-bit big-endian integer at offset. */
export function readU16BE(bytes: Uint8Array, offset: number): number {
  return bytes[offset] * 0x100 + bytes[offset + 1];
}

/** Unsigned 32-bit big-endian integer at offset (may be at or above 2^31). */
export function readU32BE(bytes: Uint8Array, offset: number): number {
  return (
    ((bytes[offset] << 24) |
      (bytes[offset + 1] << 16) |
      (bytes[offset + 2] << 8) |
      bytes[offset + 3]) >>>
    0
  );
}

/** Unsigned 16-bit big-endian integer, 2 bytes. */
export function writeU16BE(value: number): Uint8Array {
  if (!Number.isInteger(value) || value < 0 || value > 0xffff) {
    throw new RangeError('u16 out of range');
  }
  return new Uint8Array([(value >>> 8) & 0xff, value & 0xff]);
}

/** Unsigned 32-bit big-endian integer, 4 bytes. */
export function writeU32BE(value: number): Uint8Array {
  if (!Number.isInteger(value) || value < 0 || value > 0xffffffff) {
    throw new RangeError('u32 out of range');
  }
  return new Uint8Array([
    (value >>> 24) & 0xff,
    (value >>> 16) & 0xff,
    (value >>> 8) & 0xff,
    value & 0xff,
  ]);
}

/**
 * The bytes in memory of their own, so that nothing the caller does later
 * changes them. (`slice()` of a Node Buffer shares its memory.)
 */
export function copyBytes(bytes: Uint8Array): Uint8Array {
  if (!ArrayBuffer.isView(bytes) || bytes.BYTES_PER_ELEMENT !== 1) {
    throw new TypeError('not bytes');
  }
  return new Uint8Array(bytes);
}

/** One new array holding every part in order. */
export function concat(...parts: readonly Uint8Array[]): Uint8Array {
  let length = 0;
  for (const part of parts) length += part.length;
  const out = new Uint8Array(length);
  let offset = 0;
  for (const part of parts) {
    out.set(part, offset);
    offset += part.length;
  }
  return out;
}

/** Byte equality without an early return inside the common length. */
export function equal(a: Uint8Array, b: Uint8Array): boolean {
  if (a.length !== b.length) return false;
  let difference = 0;
  for (let i = 0; i < a.length; i++) difference |= a[i] ^ b[i];
  return difference === 0;
}

/** Canonical UUID text, in lower case, to its 16 bytes; null if malformed. */
export function uuidToBytes(text: string): Uint8Array | null {
  if (typeof text !== 'string' || text.length !== 36) return null;
  if (
    text.charCodeAt(8) !== 45 ||
    text.charCodeAt(13) !== 45 ||
    text.charCodeAt(18) !== 45 ||
    text.charCodeAt(23) !== 45
  ) {
    return null;
  }
  const out = new Uint8Array(16);
  let at = 0;
  for (let i = 0; i < 36; i++) {
    if (i === 8 || i === 13 || i === 18 || i === 23) continue;
    const high = hexValue(text.charCodeAt(i));
    const low = hexValue(text.charCodeAt(i + 1));
    if (high < 0 || low < 0 || at >= 16) return null;
    out[at++] = (high << 4) | low;
    i++;
  }
  return at === 16 ? out : null;
}

/** 16 raw bytes to canonical lowercase UUID text; null for another length. */
export function bytesToUuid(bytes: Uint8Array): string | null {
  if (bytes.length !== 16) return null;
  let out = '';
  for (let i = 0; i < 16; i++) {
    if (i === 4 || i === 6 || i === 8 || i === 10) out += '-';
    const byte = bytes[i];
    out += HEX[byte >> 4] + HEX[byte & 0x0f];
  }
  return out;
}
