/**
 * Whether this browser's user said "No thanks" to the classic shell's "Try the new design?" banner.
 * Kept in localStorage, per browser: the choice is not an account setting. Every storage access is in
 * try/catch (private windows and blocked site data throw), and then the answer lives in memory for the
 * page's lifetime.
 */
export const NEW_DESIGN_BANNER_DISMISSED_KEY = 'semaphore-new-design-banner-dismissed';

let memoryDismissed = false;

export function readNewDesignBannerDismissed(): boolean {
  if (memoryDismissed) return true;
  try {
    return window.localStorage.getItem(NEW_DESIGN_BANNER_DISMISSED_KEY) === 'true';
  } catch {
    return false;
  }
}

export function dismissNewDesignBanner(): void {
  memoryDismissed = true;
  try {
    window.localStorage.setItem(NEW_DESIGN_BANNER_DISMISSED_KEY, 'true');
  } catch {
    // Storage unavailable: the memory flag holds it for this page.
  }
}

/** For tests: forget the in-memory answer. */
export function resetNewDesignBannerMemory(): void {
  memoryDismissed = false;
}
