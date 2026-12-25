import { describe, expect, it } from 'vitest';
import {
  ANDROID_APP_PACKAGE,
  desktopCallbackUrl,
  desktopCancelUrl,
  desktopLoginWords,
  parseDesktopLoginParams,
  safeLoginReturnTo,
} from '../../utils/desktopLogin';

const challenge = 'c'.repeat(43);
const state = 's'.repeat(43);

describe('parseDesktopLoginParams', () => {
  const parse = (query: string) => parseDesktopLoginParams(new URLSearchParams(query));

  it('reads a well-formed link', () => {
    expect(parse(`challenge=${challenge}&state=${state}&port=51234`)).toEqual({
      challenge,
      state,
      app: 'desktop',
      port: 51234,
    });
  });

  it('reads an Android link, which has no port', () => {
    expect(parse(`challenge=${challenge}&state=${state}&return=android`)).toEqual({
      challenge,
      state,
      app: 'android',
    });
  });

  it.each([
    ['missing challenge', `state=${state}&port=51234`],
    ['short challenge', `challenge=abc&state=${state}&port=51234`],
    ['bad state', `challenge=${challenge}&state=<script>&port=51234`],
    ['privileged port', `challenge=${challenge}&state=${state}&port=80`],
    ['port out of range', `challenge=${challenge}&state=${state}&port=70000`],
    ['port with a host', `challenge=${challenge}&state=${state}&port=51234@evil.example`],
    ['missing port and return', `challenge=${challenge}&state=${state}`],
    ['return for another app', `challenge=${challenge}&state=${state}&return=ios`],
    ['return that is a URL', `challenge=${challenge}&state=${state}&return=https://evil.example`],
    ['port and return both', `challenge=${challenge}&state=${state}&port=51234&return=android`],
    ['empty return', `challenge=${challenge}&state=${state}&return=`],
  ])('refuses a link with a %s', (_name, query) => {
    expect(parse(query)).toBeNull();
  });
});

describe('callback URLs', () => {
  const params = { challenge, state, app: 'desktop' as const, port: 51234 };

  it('only ever point at the loopback listener', () => {
    expect(desktopCallbackUrl(params, 'k'.repeat(43))).toBe(
      `http://127.0.0.1:51234/callback?code=${'k'.repeat(43)}&state=${state}`,
    );
    expect(desktopCancelUrl(params)).toBe(
      `http://127.0.0.1:51234/callback?error=access_denied&state=${state}`,
    );
  });
});

describe('Android callback URLs', () => {
  const params = { challenge, state, app: 'android' as const };

  it('only ever go to the Android app, pinned to its package', () => {
    expect(ANDROID_APP_PACKAGE).toBe('app.semaphorechat.android');
    expect(desktopCallbackUrl(params, 'k'.repeat(43))).toBe(
      `intent://sign-in?code=${'k'.repeat(43)}&state=${state}#Intent;scheme=app.semaphorechat.android;package=app.semaphorechat.android;end`,
    );
    expect(desktopCancelUrl(params)).toBe(
      `intent://sign-in?error=access_denied&state=${state}#Intent;scheme=app.semaphorechat.android;package=app.semaphorechat.android;end`,
    );
  });

  it('names the app and its device', () => {
    expect(desktopLoginWords('android')).toEqual({ app: 'Android app', device: 'phone' });
    expect(desktopLoginWords('desktop')).toEqual({ app: 'desktop app', device: 'computer' });
  });
});

describe('safeLoginReturnTo', () => {
  it('allows the desktop sign-in page only', () => {
    expect(safeLoginReturnTo('/desktop-login?challenge=x')).toBe('/desktop-login?challenge=x');
    expect(safeLoginReturnTo('/desktop-login')).toBe('/desktop-login');
    expect(safeLoginReturnTo('/admin')).toBeUndefined();
    expect(safeLoginReturnTo('//evil.example/desktop-login')).toBeUndefined();
    expect(safeLoginReturnTo('/desktop-login-evil')).toBeUndefined();
    expect(safeLoginReturnTo(undefined)).toBeUndefined();
  });
});
