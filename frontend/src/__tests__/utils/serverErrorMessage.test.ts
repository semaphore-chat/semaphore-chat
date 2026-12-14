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

  it('falls back for a server error, a rate limit or a retryable answer', () => {
    expect(serverErrorMessage({ statusCode: 500, message: 'Internal server error' }, 'fallback')).toBe('fallback');
    expect(serverErrorMessage({ statusCode: 503, message: 'Service Unavailable' }, 'fallback')).toBe('fallback');
    expect(serverErrorMessage({ statusCode: 429, message: 'ThrottlerException: Too Many Requests' }, 'fallback')).toBe('fallback');
    expect(serverErrorMessage({ statusCode: 409, message: 'Busy, try again', retryable: true }, 'fallback')).toBe('fallback');
  });

  it("keeps the server's words for other 4xx answers", () => {
    expect(serverErrorMessage({ statusCode: 400, message: 'Message is too long (max 4000 characters)', retryable: false }, 'fallback')).toBe(
      'Message is too long (max 4000 characters)',
    );
    expect(serverErrorMessage({ statusCode: 404, message: 'Membership not found' }, 'fallback')).toBe('Membership not found');
  });
});
