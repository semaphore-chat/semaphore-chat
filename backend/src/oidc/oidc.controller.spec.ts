import { flowCookie } from './oidc-flow.store';
import { OidcController } from './oidc.controller';

/** The throttler is off in the e2e suite, so the limits are read here. */
describe('provider sign-in limits', () => {
  const perMinute = (handler: keyof OidcController): unknown =>
    Reflect.getMetadata(
      'THROTTLER:LIMITlong',
      OidcController.prototype[handler] as object,
    );

  it.each([
    ['start', 20],
    ['callback', 20],
    ['resolve', 20],
    ['create', 10],
    ['linkExisting', 10],
  ] as const)('%s takes %d a minute from one address', (handler, limit) => {
    expect(perMinute(handler)).toBe(limit);
  });
});

describe('flowCookie', () => {
  const id = 'abcdefghijklmnopqrstuvwxyz';

  it('is a __Host- cookie when the server is on https', () => {
    expect(flowCookie(id, 'https://chat.test/api/auth/oidc/callback')).toEqual({
      name: '__Host-oidc-abcdefghijkl',
      options: { path: '/', httpOnly: true, sameSite: 'lax', secure: true },
    });
  });

  it('has a plain name on http', () => {
    const cookie = flowCookie(id, 'http://chat.lan/api/auth/oidc/callback');
    expect(cookie.name).toBe('oidc-abcdefghijkl');
    expect(cookie.options.secure).toBe(false);
  });
});
