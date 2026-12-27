/**
 * The JSON rules shared by message and note bodies. UTF-8 must be valid, a
 * byte order mark is refused, the body is an object, nesting is at most 32
 * arrays and objects deep, no number is non-finite, no string holds a lone
 * surrogate, whole numbers count by value (`1.0` is 1, `-0` is 0), and of a
 * field given twice the last counts. All of these hold anywhere in the text,
 * also in a field nobody knows and in one a later field replaces.
 */

export type JsonValue =
  | null
  | boolean
  | number
  | string
  | JsonValue[]
  | JsonObject;

export interface JsonObject {
  readonly [key: string]: JsonValue;
}

export const MAX_JSON_DEPTH = 32;
export const MAX_WHOLE = 9007199254740991;

interface Utf8Decoder {
  decode(input: Uint8Array): string;
}

interface Utf8Encoder {
  encode(input: string): Uint8Array;
}

function decoderConstructor(): new (
  label?: string,
  options?: { fatal?: boolean; ignoreBOM?: boolean },
) => Utf8Decoder {
  const globalValue: object = globalThis;
  const ctor: unknown = 'TextDecoder' in globalValue ? globalValue.TextDecoder : undefined;
  if (typeof ctor !== 'function') throw new Error('UTF-8 decoder is unavailable');
  // The platform's decoder constructor, checked as a function just above.
  const made = ctor as unknown as new (
    label?: string,
    options?: { fatal?: boolean; ignoreBOM?: boolean },
  ) => Utf8Decoder;
  return made;
}

function encoderConstructor(): new () => Utf8Encoder {
  const globalValue: object = globalThis;
  const ctor: unknown = 'TextEncoder' in globalValue ? globalValue.TextEncoder : undefined;
  if (typeof ctor !== 'function') throw new Error('UTF-8 encoder is unavailable');
  // The platform's encoder constructor, checked as a function just above.
  const made = ctor as unknown as new () => Utf8Encoder;
  return made;
}

/** Valid UTF-8 to text; null for invalid UTF-8. Keeps a leading BOM so it can be refused. */
export function decodeUtf8(bytes: Uint8Array): string | null {
  const TextDecoderImpl = decoderConstructor();
  const decoder = new TextDecoderImpl('utf-8', { fatal: true, ignoreBOM: true });
  try {
    return decoder.decode(bytes);
  } catch {
    return null;
  }
}

/** Text to its UTF-8 bytes. */
export function encodeUtf8(text: string): Uint8Array {
  const TextEncoderImpl = encoderConstructor();
  return new TextEncoderImpl().encode(text);
}

/** Length in bytes of a string in UTF-8. */
export function utf8ByteLength(text: string): number {
  return encodeUtf8(text).length;
}

function hexDigit(code: number): number {
  if (code >= 48 && code <= 57) return code - 48;
  if (code >= 65 && code <= 70) return code - 55;
  if (code >= 97 && code <= 102) return code - 87;
  return -1;
}

function hex4(text: string, at: number): number {
  if (at + 4 > text.length) return -1;
  let value = 0;
  for (let i = 0; i < 4; i++) {
    const digit = hexDigit(text.charCodeAt(at + i));
    if (digit < 0) return -1;
    value = value * 16 + digit;
  }
  return value;
}

function numberTokenEnd(text: string, at: number): number {
  let i = at;
  if (text.charCodeAt(i) === 45) i++;
  while (i < text.length) {
    const code = text.charCodeAt(i);
    if (code >= 48 && code <= 57) i++;
    else break;
  }
  if (text.charCodeAt(i) === 46) {
    i++;
    while (i < text.length) {
      const code = text.charCodeAt(i);
      if (code >= 48 && code <= 57) i++;
      else break;
    }
  }
  if (text.charCodeAt(i) === 101 || text.charCodeAt(i) === 69) {
    i++;
    if (text.charCodeAt(i) === 43 || text.charCodeAt(i) === 45) i++;
    while (i < text.length) {
      const code = text.charCodeAt(i);
      if (code >= 48 && code <= 57) i++;
      else break;
    }
  }
  return i;
}

/**
 * Rules that JSON.parse alone does not hold: BOM, depth, lone surrogate
 * escapes and non-finite numbers, checked over the whole text before parsing.
 */
function scanText(text: string): boolean {
  if (text.length > 0 && text.charCodeAt(0) === 0xfeff) return false;
  let depth = 0;
  let inString = false;
  let escaped = false;
  let i = 0;
  while (i < text.length) {
    const code = text.charCodeAt(i);
    if (inString) {
      if (escaped) {
        escaped = false;
        if (code === 117) {
          const value = hex4(text, i + 1);
          if (value < 0) return false;
          i += 4;
          if (value >= 0xd800 && value <= 0xdbff) {
            if (
              text.charCodeAt(i + 1) !== 92 ||
              text.charCodeAt(i + 2) !== 117
            ) {
              return false;
            }
            const low = hex4(text, i + 3);
            if (low < 0 || low < 0xdc00 || low > 0xdfff) return false;
            i += 6;
          } else if (value >= 0xdc00 && value <= 0xdfff) {
            return false;
          }
        }
        i++;
        continue;
      }
      if (code === 92) {
        escaped = true;
      } else if (code === 34) {
        inString = false;
      }
      i++;
      continue;
    }
    if (code === 34) {
      inString = true;
      i++;
      continue;
    }
    if (code === 123 || code === 91) {
      depth++;
      if (depth > MAX_JSON_DEPTH) return false;
      i++;
      continue;
    }
    if (code === 125 || code === 93) {
      if (depth > 0) depth--;
      i++;
      continue;
    }
    if (code === 45 || (code >= 48 && code <= 57)) {
      const end = numberTokenEnd(text, i);
      const written = text.slice(i, end);
      if (written.length === 0 || !Number.isFinite(Number(written))) {
        return false;
      }
      i = end;
      continue;
    }
    i++;
  }
  return true;
}

function hasLoneSurrogate(text: string): boolean {
  for (let i = 0; i < text.length; i++) {
    const code = text.charCodeAt(i);
    if (code >= 0xd800 && code <= 0xdbff) {
      const next = i + 1 < text.length ? text.charCodeAt(i + 1) : 0;
      if (next < 0xdc00 || next > 0xdfff) return true;
      i++;
    } else if (code >= 0xdc00 && code <= 0xdfff) {
      return true;
    }
  }
  return false;
}

function normalize(value: unknown): JsonValue | null {
  if (value === null || typeof value === 'boolean') return value;
  if (typeof value === 'number') {
    if (!Number.isFinite(value)) return null;
    if (Object.is(value, -0)) return 0;
    if (Number.isInteger(value) && Math.abs(value) <= MAX_WHOLE) {
      return value;
    }
    return value;
  }
  if (typeof value === 'string') {
    return hasLoneSurrogate(value) ? null : value;
  }
  if (Array.isArray(value)) {
    const out: JsonValue[] = [];
    for (const item of value) {
      const normalized = normalize(item);
      if (normalized === null && item !== null) return null;
      out.push(normalized);
    }
    return out;
  }
  if (typeof value === 'object') {
    const out: { [key: string]: JsonValue } = Object.create(null);
    for (const [key, raw] of Object.entries(value)) {
      if (hasLoneSurrogate(key)) return null;
      const normalized = normalize(raw);
      if (normalized === null && raw !== null) return null;
      out[key] = normalized;
    }
    return out;
  }
  return null;
}

/**
 * Parse a message or note body: bytes to the object it holds, or null when
 * damaged. Numbers are normalized by value; objects have a null prototype.
 */
export function parseJsonObject(bytes: Uint8Array): JsonObject | null {
  const text = decodeUtf8(bytes);
  if (text === null) return null;
  if (!scanText(text)) return null;
  let parsed: unknown;
  try {
    parsed = JSON.parse(text);
  } catch {
    return null;
  }
  if (typeof parsed !== 'object' || parsed === null || Array.isArray(parsed)) {
    return null;
  }
  const normalized = normalize(parsed);
  if (normalized === null || Array.isArray(normalized)) return null;
  if (typeof normalized !== 'object') return null;
  return normalized as JsonObject;
}

/** Read an own field, so `__proto__` and the prototype chain change nothing. */
export function own(object: JsonObject, key: string): JsonValue | undefined {
  return Object.prototype.hasOwnProperty.call(object, key)
    ? object[key]
    : undefined;
}

/** Count Unicode code points, as Rust's `chars().count()` and the limits do. */
export function codePointLength(text: string): number {
  let count = 0;
  for (let i = 0; i < text.length; i++) {
    const code = text.charCodeAt(i);
    if (code >= 0xd800 && code <= 0xdbff && i + 1 < text.length) {
      const next = text.charCodeAt(i + 1);
      if (next >= 0xdc00 && next <= 0xdfff) i++;
    }
    count++;
  }
  return count;
}
