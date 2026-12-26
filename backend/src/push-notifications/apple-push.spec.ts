import { isApplePushEndpoint } from './apple-push';

describe('isApplePushEndpoint', () => {
  it.each([
    ['web.push.apple.com', 'https://web.push.apple.com/abc/def'],
    ['another Apple subdomain', 'https://foo.push.apple.com/abc'],
    ['uppercase host', 'https://WEB.PUSH.APPLE.COM/abc'],
    ['a path and query', 'https://web.push.apple.com:443/abc?x=1'],
  ])('recognises %s', (_name, endpoint) => {
    expect(isApplePushEndpoint(endpoint)).toBe(true);
  });

  it.each([
    ['a lookalike host', 'https://push.apple.com.example.org/abc'],
    ['a non-Apple host ending in apple.com', 'https://notpush.apple.com/abc'],
    ['a malformed URL', 'not a url'],
    ['a relative path', '/web.push.apple.com'],
    [
      'a Firefox endpoint',
      'https://updates.push.services.mozilla.com/wpush/v2/x',
    ],
    ['a Chrome endpoint', 'https://fcm.googleapis.com/fcm/send/x'],
    ['a UnifiedPush ntfy endpoint', 'https://ntfy.sh/upAbc'],
  ])('rejects %s', (_name, endpoint) => {
    expect(isApplePushEndpoint(endpoint)).toBe(false);
  });
});
