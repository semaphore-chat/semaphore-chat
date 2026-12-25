/**
 * The banners that need no account and no socket: an update of the web app, and the offer
 * to install it. The signed-in shell and the sign-in screens both show them.
 */
import { useInstallOffer, useWebUpdate } from '../../../data/pwa';
import type { ShellBannersModel } from './shellBannersModel';

export function useBrowserBanners(): Pick<ShellBannersModel, 'webUpdate' | 'install'> {
  const webUpdate = useWebUpdate();
  const installOffer = useInstallOffer();
  return {
    webUpdate: webUpdate && { onReload: webUpdate.reload, held: webUpdate.held },
    install: installOffer && {
      ios: installOffer.ios,
      onInstall: () => {
        if (!installOffer.installing) void installOffer.install();
      },
      onDismiss: installOffer.dismiss,
    },
  };
}
