import { useEffect } from 'react';
import { useElectronAPI } from '../contexts/ElectronContext';
import { collectNativeHandover } from '../utils/nativeHandover';
import { logger } from '../utils/logger';

/**
 * At each start of the desktop app, hands the server address and a few
 * settings to the main process, which writes them where the native app looks
 * on its first run (electron/native-handover.ts). Nothing on the web.
 */
export function useNativeHandover(): void {
  const electronAPI = useElectronAPI();
  useEffect(() => {
    electronAPI?.saveNativeHandover?.(collectNativeHandover())?.catch((error) => {
      logger.warn('[nativeHandover] could not save:', error);
    });
  }, [electronAPI]);
}
