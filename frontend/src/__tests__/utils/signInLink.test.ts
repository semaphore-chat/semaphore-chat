import { afterEach, describe, expect, it, vi } from 'vitest';
import {
  forgetOpenedLink,
  formatTypedCode,
  installSignInLinkCapture,
  onOpenedLink,
  openedLink,
  readLinkQuery,
  readScannedLink,
  readTypedCode,
} from '../../utils/signInLink';

const SECRET = 'S3cr3t_-'.padEnd(43, 'x');
const ORIGIN = 'https://chat.example.com';

describe('readLinkQuery', () => {
  it('reads v and s, and ignores other parameters', () => {
    expect(readLinkQuery(`v=1&s=${SECRET}`)).toEqual({ kind: 'ok', secret: SECRET });
    expect(readLinkQuery(`x=1&s=${SECRET}&e2ee=abc&v=1`)).toEqual({ kind: 'ok', secret: SECRET });
  });

  it.each([
    ['no version', `s=${SECRET}`],
    ['no secret', 'v=1'],
    ['nothing', ''],
    ['version twice', `v=1&v=1&s=${SECRET}`],
    ['secret twice', `v=1&s=${SECRET}&s=${SECRET}`],
    ['version 0', `v=0&s=${SECRET}`],
    ['version not a number', `v=one&s=${SECRET}`],
    ['short secret', `v=1&s=${SECRET.slice(1)}`],
    ['long secret', `v=1&s=${SECRET}a`],
    ['odd characters', `v=1&s=${SECRET.slice(1)}%`],
    ['bare s', 'v=1&s'],
  ])('refuses %s', (_name, query) => {
    expect(readLinkQuery(query)).toEqual({ kind: 'notOurs' });
  });

  it('says a higher version is newer, whatever its secret looks like', () => {
    expect(readLinkQuery('v=2&s=short')).toEqual({ kind: 'newer' });
    expect(readLinkQuery('v=3')).toEqual({ kind: 'newer' });
  });
});

describe('readScannedLink', () => {
  it('accepts this server only', () => {
    expect(readScannedLink(`${ORIGIN}/#/link?v=1&s=${SECRET}`, ORIGIN)).toEqual({ kind: 'ok', secret: SECRET });
    expect(readScannedLink(`HTTPS://CHAT.example.com:443/#/link?v=1&s=${SECRET}`, ORIGIN).kind).toBe('ok');
  });

  it.each([
    'https://evil.example.com',
    'http://chat.example.com',
    'https://chat.example.com:8443',
    'https://chat.example.com.evil.net',
  ])('explains another server: %s', (server) => {
    expect(readScannedLink(`${server}/#/link?v=1&s=${SECRET}`, ORIGIN)).toEqual({
      kind: 'otherServer',
      host: new URL(server).host,
    });
  });

  it.each([
    'hello',
    'https://chat.example.com/',
    `${ORIGIN}/#/join/abc`,
    `javascript:alert(1)#/link?v=1&s=${SECRET}`,
    `https://user@chat.example.com/#/link?v=1&s=${SECRET}`,
    `https://chat.example.com\\@evil.net/#/link?v=1&s=${SECRET}`,
    `${ORIGIN}/#/link?v=1&s=${SECRET} x`,
    `${ORIGIN}/#/link?v=1&s=${SECRET}&p=${'a'.repeat(2100)}`,
  ])('refuses %s', (text) => {
    expect(readScannedLink(text, ORIGIN)).toEqual({ kind: 'notOurs' });
  });
});

describe('the typed code', () => {
  it('reads any case, spaces and dashes', () => {
    expect(readTypedCode('kxrt-wmpb')).toBe('KXRTWMPB');
    expect(readTypedCode(' KXRT WMPB ')).toBe('KXRTWMPB');
    expect(readTypedCode('KXRT\u2013WMPB')).toBe('KXRTWMPB');
  });

  it.each(['', 'KXRT', 'KXRTWMPBB', 'AAAAAAAA', 'KXRT-WMP1'])('refuses %s', (typed) => {
    expect(readTypedCode(typed)).toBeNull();
  });

  it('formats while typing and takes a code out of a paste', () => {
    expect(formatTypedCode('kxrt')).toBe('KXRT');
    expect(formatTypedCode('kxrtw')).toBe('KXRT-W');
    expect(formatTypedCode('KXRT-WMPB')).toBe('KXRT-WMPB');
    expect(formatTypedCode('KXRT-WMPBX')).toBe('KXRT-WMPB');
    expect(formatTypedCode('Your code: kxrt wmpb.')).toBe('KXRT-WMPB');
    expect(formatTypedCode('there is no code in this sentence at all')).toBe('');
    expect(formatTypedCode('KXRT-WMPB or BCDF-GHJK')).toBe('');
  });
});

describe('a link the page was opened with', () => {
  let stop: (() => void) | undefined;
  afterEach(() => {
    stop?.();
    forgetOpenedLink();
    window.history.replaceState(null, '', '/');
  });

  it('leaves the address bar and history at once, and reaches neither storage nor the console', () => {
    const spies = (['log', 'info', 'warn', 'error', 'debug'] as const).map((name) =>
      vi.spyOn(console, name).mockImplementation(() => undefined),
    );
    const setItem = vi.spyOn(Storage.prototype, 'setItem');
    window.history.replaceState({ idx: 0 }, '', `/?a=1#/link?v=1&s=${SECRET}`);
    const length = window.history.length;

    stop = installSignInLinkCapture();

    expect(window.location.hash).toBe('#/link');
    expect(window.location.search).toBe('?a=1');
    expect(window.history.length).toBe(length);
    expect(window.history.state).toEqual({ idx: 0 });
    expect(openedLink()).toEqual({ kind: 'ok', secret: SECRET });
    expect(setItem).not.toHaveBeenCalled();
    for (const spy of spies) expect(spy).not.toHaveBeenCalled();
    vi.restoreAllMocks();
  });

  it('is also taken from a link opened later, before the next listener looks', () => {
    stop = installSignInLinkCapture();
    const heard = vi.fn();
    const off = onOpenedLink(heard);
    const seen: string[] = [];
    const router = () => seen.push(window.location.hash);
    window.addEventListener('popstate', router);

    window.history.pushState(null, '', `#/link?v=1&s=${SECRET}`);
    window.dispatchEvent(new PopStateEvent('popstate'));

    expect(seen).toEqual(['#/link']);
    expect(heard).toHaveBeenCalledTimes(1);
    window.removeEventListener('popstate', router);
    off();
  });

  it.each(['#link', '#/%6Cink', '#//link/', '#/LINK', '#./link'])(
    'cleans %s, another spelling of the page',
    (path) => {
      window.history.replaceState(null, '', `/${path}?v=1&s=${SECRET}`);
      stop = installSignInLinkCapture();
      expect(window.location.hash).toBe('#/link');
      expect(openedLink()).toEqual({ kind: 'ok', secret: SECRET });
    },
  );

  it.each(['#/links', '#/join/link', '#/%E0link', '#%2Flink'])('does not take %s for it', (path) => {
    window.history.replaceState(null, '', `/${path}?v=1`);
    stop = installSignInLinkCapture();
    expect(window.location.hash).toBe(`${path}?v=1`);
    expect(openedLink()).toBeNull();
  });

  it('leaves other addresses alone', () => {
    window.history.replaceState(null, '', '/#/reset-password?token=abc');
    stop = installSignInLinkCapture();
    expect(window.location.hash).toBe('#/reset-password?token=abc');
    expect(openedLink()).toBeNull();
  });
});
