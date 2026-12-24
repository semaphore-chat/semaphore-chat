/**
 * The banner row (AppFrame `banner`) for a model, or undefined with nothing to show. The signed-in frame and
 * the sign-in screens both use it.
 */
import { useEffect, type JSX } from 'react';
import type { useWidthRange } from '../../../kit';
import { forgetAnnouncementsExcept } from '../../bannerMemory';
import { ScreenBoundary } from '../frame/ScreenBoundary';
import { ShellBanners } from './ShellBanners';
import { presentBanners, visibleBanners, type ShellBannersModel } from './shellBannersModel';

export function useBannerRow(model: ShellBannersModel, range: ReturnType<typeof useWidthRange>): JSX.Element | undefined {
  // With the last notice gone the row unmounts before it can forget it, so that is done here.
  const none = presentBanners(model).length === 0;
  useEffect(() => {
    if (none) forgetAnnouncementsExcept(new Set());
  }, [none]);
  if (visibleBanners(model, range).length === 0) return undefined;
  // A crash in the row costs the row, not the screen under it.
  return (
    <ScreenBoundary resetKey="banners" fallback={null}>
      <ShellBanners {...model} />
    </ScreenBoundary>
  );
}
