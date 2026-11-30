/**
 * What a failed sign-in was, for the screens to say it: credentials (401), too many attempts
 * (429), the request never reached the server (no status), or the server failed (anything else).
 */
import { describe, it, expect } from 'vitest';
import { authErrorKind } from '../../data/auth';

describe('authErrorKind', () => {
  it('401 is a wrong username or password', () => {
    expect(authErrorKind({ statusCode: 401, message: 'Unauthorized' })).toBe('credentials');
  });

  it('429 is too many attempts', () => {
    expect(authErrorKind({ statusCode: 429, message: 'Too Many Requests' })).toBe('rateLimited');
  });

  it('an error with no status never reached the server', () => {
    expect(authErrorKind(new TypeError('Failed to fetch'))).toBe('network');
    expect(authErrorKind(undefined)).toBe('network');
  });

  it('500 (and every other status) is the server failing', () => {
    expect(authErrorKind({ statusCode: 500, message: 'Internal server error' })).toBe('server');
    expect(authErrorKind({ status: 503 })).toBe('server');
  });
});
