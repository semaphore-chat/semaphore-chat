/**
 * The app-wide notices on the sign-in screens, in the frame's banner row: the network gone, an update, the offer
 * to install. The same views and rules as the signed-in shell's row (pieces/ShellBanners), with the part of its
 * model that needs no account.
 */
import type { JSX, ReactNode } from 'react';
import { FrameBannerProvider, useWidthRange } from '../../../kit';
import { useBrowserOnline } from '../../../data/pwa';
import { NO_BANNERS, type ShellBannersModel } from '../pieces/shellBannersModel';
import { useBannerRow } from '../pieces/useBannerRow';
import { useBrowserBanners } from '../pieces/useBrowserBanners';

export function AuthBanners({ children }: { children: ReactNode }): JSX.Element {
  const online = useBrowserOnline();
  const range = useWidthRange();
  const model: ShellBannersModel = { ...NO_BANNERS, ...useBrowserBanners(), connection: online ? null : 'offline' };
  return <FrameBannerProvider value={useBannerRow(model, range)}>{children}</FrameBannerProvider>;
}
