import { publicBaseUrl } from './public-url.util';

describe('publicBaseUrl', () => {
  it.each([
    ['https://Chat.Test', 'https://chat.test'],
    ['HTTPS://chat.test:443/', 'https://chat.test'],
    ['http://chat.test:80', 'http://chat.test'],
    [' https://chat.test:8443/sub/ ', 'https://chat.test:8443/sub'],
  ])('writes %j as %s', (typed, normal) => {
    expect(publicBaseUrl(typed, null)).toBe(normal);
    expect(publicBaseUrl(undefined, typed)).toBe(normal);
  });

  it.each(['chat.test', 'chat.test:443', 'ftp://chat.test', '', '/chat'])(
    'reads %j as not set',
    (value) => {
      expect(publicBaseUrl(value, null)).toBeNull();
      expect(publicBaseUrl(value, 'https://saved.test')).toBe(
        'https://saved.test',
      );
    },
  );
});
