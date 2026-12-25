/**
 * Where the user's (and a community's) settings' Back leaves to: the Lounge path shown before settings were opened. Eager and tiny, and kept
 * out of the Lounge's modules on purpose: sign-out (`sessionState`) clears it, and the first load must
 * not pull any Lounge module in (`scripts/check-bundle-budget.mjs`).
 */
import { previousPathname } from './routeMemory';
import { USER_SETTINGS_PATH } from './loungeRoutes';

/** The user's settings, or a community's (`/community/:id/settings...`, C4 U3a): moving between them keeps the way back. */
const COMMUNITY_SETTINGS = /^\/community\/[^/]+\/settings(\/|$)/;

const isSettingsPath = (path: string) =>
  path === USER_SETTINGS_PATH || path.startsWith(`${USER_SETTINGS_PATH}/`) || COMMUNITY_SETTINGS.test(path);

let returnPath: string | null = null;

/**
 * Notes where settings were opened from: the Lounge path shown before the first settings path (none, from the old
 * shell or a cold start, forgets an earlier one). Called on every settings render; a move between sections keeps it.
 */
export function noteSettingsEntry(): void {
  const previous = previousPathname();
  if (previous === null) returnPath = null;
  else if (!isSettingsPath(previous)) returnPath = previous;
}

/** Where Back leaves settings to: where they were opened from, else home (a cold start, or from a page without the shell). */
export function settingsReturnPath(): string {
  return returnPath ?? '/';
}

/** Settings were left (or the session ended): the next visit notes its own way back. Also for tests. */
export function forgetSettingsReturn(): void {
  returnPath = null;
}
