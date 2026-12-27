/**
 * Reading a sign-in code (#1170): the link a signed-in device shows (`<server>/#/link?v=1&s=<secret>`) and the
 * eight letters typed instead. The same rules as core's `link_code.rs`.
 *
 * Everything read here is a secret: never log or store it. A link this page was opened with is taken out of the
 * address bar at once (`installSignInLinkCapture`) and kept in this module's memory until the screen uses it.
 */

/** The typed code's letters: no vowels, so it spells nothing (the server's `USER_CODE_ALPHABET`). */
const ALPHABET = 'BCDFGHJKLMNPQRSTVWXZ';
const LETTERS = 8;
/** The longest text read as a link. */
const MAX_LINK_LENGTH = 2048;
/** The version of the link this app reads. */
const VERSION = 1;
const LINK_PATH = '#/link';

export type LinkRead =
  | { kind: 'ok'; secret: string }
  /** Ours, with a higher version than this app reads. */
  | { kind: 'newer' }
  | { kind: 'notOurs' };

const NOT_OURS = { kind: 'notOurs' } as const;

/** `v` and `s` of a link's query, each once. Other parameters are ignored. */
export function readLinkQuery(query: string): LinkRead {
  const values: Record<'v' | 's', string[]> = { v: [], s: [] };
  for (const pair of query.split('&')) {
    const at = pair.indexOf('=');
    const name = at === -1 ? pair : pair.slice(0, at);
    if (name === 'v' || name === 's') values[name].push(at === -1 ? '' : pair.slice(at + 1));
  }
  if (values.v.length !== 1 || values.s.length > 1) return NOT_OURS;
  if (!/^\d{1,9}$/.test(values.v[0])) return NOT_OURS;
  const version = Number(values.v[0]);
  // Before the secret: a later version may write it another way.
  if (version > VERSION) return { kind: 'newer' };
  const secret = values.s[0];
  if (version !== VERSION || secret === undefined || !/^[A-Za-z0-9_-]{43}$/.test(secret)) return NOT_OURS;
  return { kind: 'ok', secret };
}

export type ScannedLink =
  | Exclude<LinkRead, { kind: 'newer' }>
  | { kind: 'newer' }
  /** A sign-in code, for a server that isn't this page's: `host` is shown, never opened. */
  | { kind: 'otherServer'; host: string };

/** The text of a scanned QR code, for a page served from `origin`. */
export function readScannedLink(text: string, origin: string): ScannedLink {
  const link = text.trim();
  // A backslash reads as a slash to a URL parser: a different host than it looks like.
  if (link.length > MAX_LINK_LENGTH || /[\s\\\p{Cc}]/u.test(link)) return NOT_OURS;
  const at = link.indexOf('#');
  const address = at === -1 ? '' : link.slice(0, at);
  const fragment = at === -1 ? '' : link.slice(at);
  if (!/^https?:\/\//i.test(address) || !fragment.startsWith(`${LINK_PATH}?`)) return NOT_OURS;
  let url: URL;
  try {
    url = new URL(address);
  } catch {
    return NOT_OURS;
  }
  if (url.username !== '' || url.password !== '' || url.search !== '') return NOT_OURS;
  const read = readLinkQuery(fragment.slice(LINK_PATH.length + 1));
  if (read.kind === 'notOurs') return read;
  return url.origin === origin ? read : { kind: 'otherServer', host: url.host };
}

/** Spaces and dashes of any kind, which a keyboard may put in by itself. */
const SEPARATOR = /[\s\u2010-\u2015\u2212-]/;
const SEPARATORS = new RegExp(SEPARATOR, 'g');

/** The typed letters as the server takes them (upper case, no dash), or null when they are not a code. */
export function readTypedCode(typed: string): string | null {
  const letters = typed.replace(SEPARATORS, '');
  // ASCII only: a letter that merely looks like one of ours is not one.
  return letters.length === LETTERS && [...letters].every((c) => /[a-z]/i.test(c) && ALPHABET.includes(c.toUpperCase()))
    ? letters.toUpperCase()
    : null;
}

const upper = (c: string) => (/[a-z]/.test(c) ? c.toUpperCase() : c);

/** The codes standing on their own in `text`: four letters and four more, with no letter or digit on either side. */
function codesIn(text: string): string[] {
  const chars = [...text];
  const word = (c: string | undefined) => c !== undefined && /[\p{L}\p{N}]/u.test(c);
  const found: string[] = [];
  for (let start = 0; start < chars.length; start += 1) {
    if (word(chars[start - 1])) continue;
    let code = '';
    let at = start;
    while (code.length < LETTERS && at < chars.length) {
      const c = upper(chars[at]);
      if (code.length === LETTERS / 2 && SEPARATOR.test(c)) {
        at += 1;
        continue;
      }
      if (!ALPHABET.includes(c)) break;
      code += c;
      at += 1;
    }
    if (code.length === LETTERS && !word(chars[at])) {
      found.push(code);
      start = at - 1;
    }
  }
  return found;
}

/**
 * What the typing field shows for `input`: the code's letters only, with the dash after the fourth once there is a
 * fifth. A code with other text around it (a paste) is taken out of it; a longer text with no code, or more than
 * one, shows nothing rather than letters picked from its words.
 */
export function formatTypedCode(input: string): string {
  const codes = codesIn(input);
  let letters: string;
  if (codes.length === 1) {
    letters = codes[0];
  } else if (input.replace(SEPARATORS, '').length > LETTERS + 1) {
    // One more than a code is typing on past a full field.
    letters = '';
  } else {
    letters = [...input].map(upper).filter((c) => ALPHABET.includes(c)).slice(0, LETTERS).join('');
  }
  return letters.length > LETTERS / 2 ? `${letters.slice(0, 4)}-${letters.slice(4)}` : letters;
}

let opened: LinkRead | null = null;
const listeners = new Set<() => void>();

/** What the link this page was opened with said, until `forgetOpenedLink`. */
export const openedLink = (): LinkRead | null => opened;

export function forgetOpenedLink(): void {
  opened = null;
}

export function onOpenedLink(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

function decodeSegment(segment: string): string {
  try {
    return decodeURIComponent(segment);
  } catch {
    return segment;
  }
}

/** Whether the router would take `path`, the part of a hash before its query, as `/link`. */
function isLinkPath(path: string): boolean {
  const parts = path.split('/').map(decodeSegment).filter((part) => part !== '' && part !== '.');
  return parts.length === 1 && parts[0].toLowerCase() === 'link';
}

/** Takes the query of a `#/link?…` address out of the address bar and history, and keeps what it said. */
function takeLinkFromAddressBar(): void {
  const { pathname, search, hash } = window.location;
  const at = hash.indexOf('?');
  if (at === -1 || !isLinkPath(hash.slice(1, at).split('#')[0])) return;
  const query = hash.slice(at + 1);
  window.history.replaceState(window.history.state, '', `${pathname}${search}${LINK_PATH}`);
  // A bare "?" is nobody's code.
  if (query === '') return;
  opened = readLinkQuery(query);
  listeners.forEach((listener) => listener());
}

/**
 * For the page's start, before the router exists: its listeners must find the address already cleaned. Also
 * catches a link opened in this tab later. Returns the function that stops listening (tests).
 */
export function installSignInLinkCapture(): () => void {
  takeLinkFromAddressBar();
  window.addEventListener('popstate', takeLinkFromAddressBar);
  window.addEventListener('hashchange', takeLinkFromAddressBar);
  return () => {
    window.removeEventListener('popstate', takeLinkFromAddressBar);
    window.removeEventListener('hashchange', takeLinkFromAddressBar);
  };
}
