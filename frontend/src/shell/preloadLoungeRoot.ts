/**
 * Starts the new shell's chunk before React renders, when this browser already knows it will show it (a `?design=`
 * link, this tab's preview, or the cached setting, which is on unless the user turned it off). Without this the
 * fetch waits for the sign-in check and the app's own chunk, and the first screen after it waits again.
 * A failure is left to the shell's own load, which retries and shows it.
 */
import { readCachedNewDesign } from '../contexts/newDesignCache';
import { isElectron } from '../utils/platform';
import { parseDesignParam, readDesignPreview } from './designPreview';
import { loadLoungeRoot } from './loungeRootChunk';

/** `hash` is `window.location.hash` (the app uses a HashRouter, so a route's search string is inside it). */
export function preloadLoungeRoot(hash: string): void {
  // The desktop app keeps the old shell.
  if (isElectron()) return;
  const queryStart = hash.indexOf('?');
  const param = parseDesignParam(queryStart < 0 ? '' : hash.slice(queryStart));
  const override = param === 'reset' ? null : (param ?? readDesignPreview());
  if (override === null ? readCachedNewDesign() : override === 'lounge') {
    loadLoungeRoot().catch(() => undefined);
  }
}
