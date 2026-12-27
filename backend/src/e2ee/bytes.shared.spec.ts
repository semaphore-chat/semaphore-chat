import { e2ee } from '@semaphore-chat/shared';

const {
  base64UrlToBytes,
  bytesToBase64Url,
  bytesToHex,
  bytesToUuid,
  concat,
  equal,
  hexToBytes,
  readU16BE,
  readU32BE,
  uuidToBytes,
  writeU16BE,
  writeU32BE,
} = e2ee;

describe('e2ee bytes', () => {
  it('round-trips hex and refuses bad text', () => {
    const bytes = new Uint8Array([0x00, 0x0f, 0xa5, 0xff]);
    expect(bytesToHex(bytes)).toBe('000fa5ff');
    expect(Array.from(hexToBytes('000fa5ff') ?? [])).toEqual([0, 15, 165, 255]);
    expect(hexToBytes('0')).toBeNull();
    expect(hexToBytes('0g')).toBeNull();
    expect(hexToBytes('000FA5FF')).toBeNull();
    expect(hexToBytes(' 00')).toBeNull();
  });

  it('round-trips base64url without padding', () => {
    const cases: [number[], string][] = [
      [[], ''],
      [[0xff], '_w'],
      [[0xfb, 0xff], '-_8'],
      [[0x00, 0x00, 0x00], 'AAAA'],
      [[0x66, 0x6f, 0x6f], 'Zm9v'],
      [[0x66, 0x6f], 'Zm8'],
    ];
    for (const [raw, encoded] of cases) {
      const bytes = new Uint8Array(raw);
      expect(bytesToBase64Url(bytes)).toBe(encoded);
      expect(Array.from(base64UrlToBytes(encoded) ?? [])).toEqual(raw);
    }
  });

  it('refuses padding, other characters and non-zero leftover bits', () => {
    expect(base64UrlToBytes('_w==')).toBeNull();
    expect(base64UrlToBytes('_w=')).toBeNull();
    expect(base64UrlToBytes('+/8')).toBeNull();
    expect(base64UrlToBytes('_w ')).toBeNull();
    expect(base64UrlToBytes('A')).toBeNull();
    expect(base64UrlToBytes('_x')).toBeNull();
    expect(base64UrlToBytes('AAB')).toBeNull();
    expect(base64UrlToBytes('AAF')).toBeNull();
    expect(Array.from(base64UrlToBytes('AAE') ?? [])).toEqual([0, 1]);
  });

  it('reads and writes unsigned big-endian numbers above 2^31', () => {
    expect(readU16BE(new Uint8Array([0x12, 0x34]), 0)).toBe(0x1234);
    expect(Array.from(writeU16BE(0xabcd))).toEqual([0xab, 0xcd]);
    const high = writeU32BE(0x80000000);
    expect(Array.from(high)).toEqual([0x80, 0, 0, 0]);
    expect(readU32BE(high, 0)).toBe(0x80000000);
    const top = writeU32BE(0xffffffff);
    expect(Array.from(top)).toEqual([0xff, 0xff, 0xff, 0xff]);
    expect(readU32BE(top, 0)).toBe(0xffffffff);
    expect(readU32BE(new Uint8Array([0, 0, 0, 1, 2, 3, 4, 5]), 3)).toBe(
      0x01020304,
    );
    expect(() => writeU16BE(0x10000)).toThrow(RangeError);
    expect(() => writeU32BE(-1)).toThrow(RangeError);
  });

  it('concatenates and compares bytes', () => {
    const joined = concat(
      new Uint8Array([1, 2]),
      new Uint8Array([]),
      new Uint8Array([3]),
    );
    expect(Array.from(joined)).toEqual([1, 2, 3]);
    expect(equal(new Uint8Array([1, 2]), new Uint8Array([1, 2]))).toBe(true);
    expect(equal(new Uint8Array([1, 2]), new Uint8Array([1, 3]))).toBe(false);
    expect(equal(new Uint8Array([1]), new Uint8Array([1, 0]))).toBe(false);
  });

  it('converts UUID text to 16 bytes and back', () => {
    const text = '3f2504e0-4f89-41d3-9a0c-0305e82c3301';
    const bytes = uuidToBytes(text);
    expect(Array.from(bytes ?? [])).toEqual([
      0x3f, 0x25, 0x04, 0xe0, 0x4f, 0x89, 0x41, 0xd3, 0x9a, 0x0c, 0x03, 0x05,
      0xe8, 0x2c, 0x33, 0x01,
    ]);
    expect(bytesToUuid(bytes ?? new Uint8Array(0))).toBe(text);
    expect(bytesToUuid(new Uint8Array(15))).toBeNull();
    expect(uuidToBytes('not a uuid')).toBeNull();
    expect(uuidToBytes(text.toUpperCase())).toBeNull();
    expect(uuidToBytes('3f2504e04f8941d39a0c0305e82c3301')).toBeNull();
    expect(uuidToBytes('3f2504e0-4f89-41d3-9a0c-0305e82c330z')).toBeNull();
  });
});
