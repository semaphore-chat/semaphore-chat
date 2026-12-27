// @vitest-environment node
import { describe, expect, it } from 'vitest';
import { sha256 } from '../../utils/sha256';

describe('sha256', () => {
  it.each([0, 1, 3, 43, 55, 56, 63, 64, 65, 200])('matches Web Crypto for %i bytes', async (length) => {
    const data = Uint8Array.from({ length }, (_, i) => (i * 37 + 11) % 256);
    expect(sha256(data)).toEqual(new Uint8Array(await crypto.subtle.digest('SHA-256', data)));
  });
});
