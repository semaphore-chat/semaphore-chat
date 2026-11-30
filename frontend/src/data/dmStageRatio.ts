/**
 * The DM call's share of the conversation's height (the ChatPane `call` slot in `split`), saved under the old
 * DM page's key, so both shells open a DM call at the size it was last given. The old page allowed 0.2-0.8; the
 * kit's ChatPane holds whatever it is given between its own limits (0.25-0.75), so a saved 0.2 shows as 0.25.
 *
 * Headless: no UI imports (see the `src/data` lint block in eslint.config.js).
 */
import { useCallback, useState } from 'react';
import { getCachedItem, setCachedItem } from '../utils/storage';

export const DM_STAGE_RATIO_KEY = 'semaphore_dm_stage_ratio';

/** Pure: the saved ratio, or undefined when none (or nonsense) is saved: the pane then uses its default. */
export function readDmStageRatio(): number | undefined {
  const saved = getCachedItem<unknown>(DM_STAGE_RATIO_KEY);
  return typeof saved === 'number' && Number.isFinite(saved) && saved > 0 && saved < 1 ? saved : undefined;
}

/** The ratio and its setter: each commit (a drag's end, a key press) is saved. Storage failures are ignored. */
export function useDmStageRatio(): [number | undefined, (ratio: number) => void] {
  const [ratio, setRatio] = useState(readDmStageRatio);
  const commit = useCallback((next: number) => {
    setRatio(next);
    setCachedItem(DM_STAGE_RATIO_KEY, next);
  }, []);
  return [ratio, commit];
}
