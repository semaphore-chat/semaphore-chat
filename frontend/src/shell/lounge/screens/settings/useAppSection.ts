/** What Settings > Get the app holds on this device; the section is listed only where there is something. */
import { useInstallPrompt } from '../../../../hooks/useInstallPrompt';
import { useNativeAppDownload } from '../../../../data/nativeAppNudge';

export function useAppSection() {
  const download = useNativeAppDownload();
  const { canInstall, promptInstall } = useInstallPrompt();
  return { shown: download !== null || canInstall, download, canInstall, promptInstall };
}
