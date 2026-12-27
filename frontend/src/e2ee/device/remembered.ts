/**
 * Two things kept in localStorage beside the store, for when the store or the
 * server can't be asked:
 *
 * - a mark per user that this browser stored chats, written with them and
 *   removed with the record;
 * - the last setting each server gave.
 *
 * Without localStorage neither is there.
 */
const KEPT = 'semaphore-e2ee:kept:';
const SETTING = 'semaphore-e2ee:setting:';

const read = (key: string): string | null => {
  try {
    return localStorage.getItem(key);
  } catch {
    return null;
  }
};

const write = (key: string, value: string | null): void => {
  try {
    if (value === null) localStorage.removeItem(key);
    else localStorage.setItem(key, value);
  } catch {
    // Nothing is remembered
  }
};

export const wasKept = (userId: string): boolean => read(KEPT + userId) !== null;
export const markKept = (userId: string): void => write(KEPT + userId, '1');
export const unmarkKept = (userId: string): void => write(KEPT + userId, null);

export const rememberSetting = (server: string, on: boolean): void => write(SETTING + server, on ? 'on' : 'off');

/** Whether the server had encrypted chats on; undefined if it never said. */
export function rememberedSetting(server: string): boolean | undefined {
  const value = read(SETTING + server);
  return value === null ? undefined : value === 'on';
}
