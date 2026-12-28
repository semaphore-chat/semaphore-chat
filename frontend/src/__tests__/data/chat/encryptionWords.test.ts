import { describe, expect, it } from 'vitest';
import * as words from '../../../data/chat/encryptionWords';

/** Every text, the ones with a name in it for one name. */
const all = Object.entries(words).map(
  ([key, value]) => [key, typeof value === 'function' ? (value as (n: string) => string)('Anna') : value] as const,
);

describe('the words of an encrypted chat', () => {
  it('says something everywhere, in American spelling and without pronouns for a person', () => {
    for (const [key, text] of all) {
      expect(text, key).toMatch(/\S/);
      expect(text, key).not.toMatch(/\b(she|her|he|his|cancelled|colour|licence)\b/i);
    }
  });

  it('gives no two states the same text by mistake', () => {
    const seen = new Map<string, string>();
    // The confirm button says what the row in the details says
    const same = new Set(['TURN_OFF']);
    for (const [key, text] of all) {
      if (!same.has(key)) expect(seen.get(text), `${key} repeats`).toBeUndefined();
      seen.set(text, key);
    }
  });

  it('names the person', () => {
    expect(words.encryptedMessageTo('Anna')).toBe('Encrypted message to Anna');
    expect(words.onLineBy(null)).toBe('You turned this on.');
    expect(words.onLineBy('Anna')).toBe('Anna turned this on.');
  });
});
