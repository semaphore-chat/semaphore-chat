import { describe, expect, it } from 'vitest';
import { voiceJoinMode } from '../../data/voiceJoin';

describe('voiceJoinMode', () => {
  it.each([
    [{ connect: true, speak: true }, 'full'],
    [{ connect: true, speak: false }, 'listen-only'],
    [{ connect: false, speak: true }, 'none'],
    [{ connect: false, speak: false }, 'none'],
  ] as const)('%o → %s', (can, mode) => {
    expect(voiceJoinMode(can)).toBe(mode);
  });
});
