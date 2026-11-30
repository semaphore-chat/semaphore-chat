/**
 * Where the user settings' Back leaves to: the Lounge path shown before settings were opened. Eager and tiny, and kept
 * out of the Lounge's modules on purpose: sign-out (`sessionState`) clears it, and a page with the new design off must
 * not load any Lounge module (`e2e/shell-switch.spec.ts`).
 */
import { previousPathname } from './routeMemory';
import { USER_SETTINGS_PATH } from './loungeRoutes';

const isSettingsPath = (path: string) => path === USER_SETTINGS_PATH || path.startsWith(`${USER_SETTINGS_PATH}/`);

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

/** Where Back leaves settings to: where they were opened from, else home (a cold start, or from the old shell). */
export function settingsReturnPath(): string {
  return returnPath ?? '/';
}

/** Settings were left (or the session ended): the next visit notes its own way back. Also for tests. */
export function forgetSettingsReturn(): void {
  returnPath = null;
}
