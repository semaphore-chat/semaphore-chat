import { describe, expect, it } from 'vitest';
import { serverErrorMessage } from '../../utils/serverErrorMessage';

describe('serverErrorMessage', () => {
  it("uses the server's message from the thrown body", () => {
    const owner = "The owner can't leave the community. Transfer ownership first, or delete the community.";
    expect(serverErrorMessage({ statusCode: 403, message: owner }, 'fallback')).toBe(owner);
    expect(serverErrorMessage({ message: ['a is wrong', 'b is wrong'] }, 'fallback')).toBe('a is wrong. b is wrong');
  });

  it('falls back for a thrown Error or a body with no message', () => {
    expect(serverErrorMessage(new TypeError('Failed to fetch'), 'fallback')).toBe('fallback');
    expect(serverErrorMessage({ statusCode: 500 }, 'fallback')).toBe('fallback');
    expect(serverErrorMessage({ message: '  ' }, 'fallback')).toBe('fallback');
    expect(serverErrorMessage(null, 'fallback')).toBe('fallback');
  });
});
