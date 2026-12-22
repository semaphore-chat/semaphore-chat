/** What Settings > Get the app holds on this device; the section is listed only where there is something. */
import { useInstallPrompt } from '../../../../hooks/useInstallPrompt';
import { useNativeAppDownload } from '../../../../data/nativeAppNudge';
import { useNativeMoveEntry } from '../../../../data/nativeMove';

export function useAppSection() {
  const download = useNativeAppDownload();
  const { canInstall, promptInstall } = useInstallPrompt();
  const move = useNativeMoveEntry();
  return { shown: download !== null || move !== null || canInstall, download, move, canInstall, promptInstall };
}
