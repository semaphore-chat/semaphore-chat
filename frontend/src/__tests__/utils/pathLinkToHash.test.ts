import { describe, it, expect } from 'vitest';
import { pathLinkToHash } from '../../utils/pathLinkToHash';

describe('pathLinkToHash', () => {
  it('rewrites a reset path with a token', () => {
    expect(
      pathLinkToHash({ pathname: '/reset-password', search: '?token=abc123', hash: '' }),
    ).toBe('/#/reset-password?token=abc123');
  });

  it('returns null when the reset path already has a hash', () => {
    expect(
      pathLinkToHash({ pathname: '/reset-password', search: '?token=abc', hash: '#/login' }),
    ).toBeNull();
  });

  it('returns null for /', () => {
    expect(pathLinkToHash({ pathname: '/', search: '', hash: '' })).toBeNull();
  });

  it('returns null for another path', () => {
    expect(pathLinkToHash({ pathname: '/settings', search: '?token=abc', hash: '' })).toBeNull();
  });
});
