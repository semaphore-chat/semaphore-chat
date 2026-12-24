/**
 * The banners that need no account and no socket: an update of the desktop app or of the web app, and the offer
 * to install it. The signed-in shell and the sign-in screens both show them.
 */
import { useAppUpdate } from '../../../data/appUpdate';
import { useInstallOffer, useWebUpdate } from '../../../data/pwa';
import type { ShellBannersModel } from './shellBannersModel';

export function useBrowserBanners(): Pick<ShellBannersModel, 'update' | 'webUpdate' | 'install'> {
  const update = useAppUpdate();
  const webUpdate = useWebUpdate();
  const installOffer = useInstallOffer();
  return {
    update:
      update.state === 'ready'
        ? { state: 'ready', version: update.version, onRestart: update.install }
        : update.state === 'error'
          ? { state: 'error', onDismiss: update.dismissError }
          : update.state === 'downloading'
            ? { state: 'downloading', progress: update.progress }
            : null,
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
