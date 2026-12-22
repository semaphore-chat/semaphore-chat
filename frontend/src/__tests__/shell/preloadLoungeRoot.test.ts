/**
 * preloadLoungeRoot (shell/preloadLoungeRoot.ts): the new shell's chunk is fetched before React renders when this
 * browser will show it, and not in the desktop app or with the new design turned off.
 */
import { describe, it, expect, vi, beforeEach } from 'vitest';
import { NEW_DESIGN_CACHE_VERSION, STORAGE_KEY } from '../../theme/constants';
import { clearDesignPreview, setDesignPreview } from '../../shell/designPreview';
import { preloadLoungeRoot } from '../../shell/preloadLoungeRoot';

const m = vi.hoisted(() => ({ electron: false, load: vi.fn(() => Promise.resolve({})) }));
vi.mock('../../utils/platform', () => ({ isElectron: () => m.electron }));
vi.mock('../../shell/loungeRootChunk', () => ({ loadLoungeRoot: m.load }));

const off = () =>
  localStorage.setItem(
    STORAGE_KEY,
    JSON.stringify({ newDesign: false, newDesignVersion: NEW_DESIGN_CACHE_VERSION }),
  );

beforeEach(() => {
  localStorage.clear();
  clearDesignPreview();
  m.electron = false;
  m.load.mockClear();
});

describe('preloadLoungeRoot', () => {
  it('loads it with nothing stored, and with a false from before the default changed', () => {
    preloadLoungeRoot('#/login');
    localStorage.setItem(STORAGE_KEY, JSON.stringify({ newDesign: false }));
    preloadLoungeRoot('');
    expect(m.load).toHaveBeenCalledTimes(2);
  });

  it('does not with the switch off, unless a link or this tab asks for it', () => {
    off();
    preloadLoungeRoot('#/');
    expect(m.load).not.toHaveBeenCalled();
    preloadLoungeRoot('#/?design=lounge');
    setDesignPreview('lounge');
    preloadLoungeRoot('#/');
    expect(m.load).toHaveBeenCalledTimes(2);
  });

  it('does not where the old shell is asked for, or in the desktop app', () => {
    preloadLoungeRoot('#/?design=classic');
    setDesignPreview('classic');
    preloadLoungeRoot('#/');
    clearDesignPreview();
    m.electron = true;
    preloadLoungeRoot('#/');
    preloadLoungeRoot('#/?design=lounge');
    expect(m.load).not.toHaveBeenCalled();
  });
});
