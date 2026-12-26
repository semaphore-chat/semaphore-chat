import { getApiBaseUrl } from '../config/env';
import { isSafariApp } from './installPrompt';

/**
 * The header the backend reads an install's device id from (#563): a sign-in
 * replaces the earlier sessions with the same id, and only those, so signing
 * in again on one device doesn't pile up sessions while two browser profiles
 * or app installs with the same user agent keep their own.
 */
export const DEVICE_ID_HEADER = 'X-Device-Id';

const STORAGE_KEY_PREFIX = 'semaphore:deviceId:';

/**
 * localStorage flag (no user data): this app made by Safari has not signed in
 * itself yet (see isOwnSessionNeeded).
 */
const OWN_SESSION_NEEDED_KEY = 'semaphore:ownSessionNeeded';

/** Ids for when localStorage is unavailable: they last as long as the page. */
const memoryIds = new Map<string, string>();

/**
 * A random v4 UUID. crypto.randomUUID only exists in secure contexts, and a
 * self-hosted instance may be served over plain HTTP on a LAN;
 * getRandomValues works everywhere. Also used for a send's nonce, which has
 * the same constraint.
 */
export function randomUuid(): string {
  if (typeof crypto.randomUUID === 'function') {
    return crypto.randomUUID();
  }
  const bytes = crypto.getRandomValues(new Uint8Array(16));
  bytes[6] = (bytes[6] & 0x0f) | 0x40; // version 4
  bytes[8] = (bytes[8] & 0x3f) | 0x80; // RFC 4122 variant
  const hex = Array.from(bytes, (b) => b.toString(16).padStart(2, '0')).join('');
  return `${hex.slice(0, 8)}-${hex.slice(8, 12)}-${hex.slice(12, 16)}-${hex.slice(16, 20)}-${hex.slice(20)}`;
}

/**
 * This install's device id for the current server: generated once, then
 * kept in localStorage. Keyed by server (a browser has one server per origin).
 */
export function getDeviceId(): string {
  const key = `${STORAGE_KEY_PREFIX}${getApiBaseUrl()}`;
  try {
    const stored = localStorage.getItem(key);
    if (stored) return stored;
    const id = randomUuid();
    // No id yet in an app made by Safari: its first start. Marked before the
    // id is stored, so a page killed in between starts over.
    if (isSafariApp()) localStorage.setItem(OWN_SESSION_NEEDED_KEY, '1');
    localStorage.setItem(key, id);
    return id;
  } catch {
    // Without a stored id every page load would look like a first start
    clearOwnSessionNeeded();
    // Storage blocked (privacy settings): an id per page load, which only
    // means sign-ins from here don't replace earlier sessions
    let id = memoryIds.get(key);
    if (!id) {
      id = randomUuid();
      memoryIds.set(key, id);
    }
    return id;
  }
}

/**
 * Whether the refresh cookie here must not be used. Safari's cookies are
 * copied into a newly added Home Screen or Dock app, but not its storage: both
 * would hold the same one-time refresh token, and the second to use it ends the
 * session for both. So until this app has signed in itself, it sends no refresh.
 * It does not sign out either, which would end Safari's session.
 */
export function isOwnSessionNeeded(): boolean {
  getDeviceId(); // Marks a first start
  try {
    return localStorage.getItem(OWN_SESSION_NEEDED_KEY) !== null;
  } catch {
    return false;
  }
}

/** This app has its own session now. */
export function clearOwnSessionNeeded(): void {
  try {
    localStorage.removeItem(OWN_SESSION_NEEDED_KEY);
  } catch {
    // Storage unavailable: nothing was saved
  }
}

/** The headers that identify this install to the auth endpoints. */
export function deviceIdHeaders(): Record<string, string> {
  return { [DEVICE_ID_HEADER]: getDeviceId() };
}
