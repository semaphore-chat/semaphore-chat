// @vitest-environment node
import { createHash } from 'node:crypto';
import { describe, expect, it } from 'vitest';
import { sha256 } from '../../utils/sha256';

describe('sha256', () => {
  it.each([0, 1, 3, 43, 55, 56, 63, 64, 65, 200])('matches Node for %i bytes', (length) => {
    const data = Uint8Array.from({ length }, (_, i) => (i * 37 + 11) % 256);
    expect(Buffer.from(sha256(data)).toString('hex')).toBe(createHash('sha256').update(data).digest('hex'));
  });
});
