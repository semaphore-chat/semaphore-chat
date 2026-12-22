import { useElectronAPI } from '../contexts/ElectronContext';
import { detectNativeAppPlatform, type NativeAppPlatform } from '../utils/nativeAppPlatform';

/** Which native app this device could use: null in Electron and where there is none. Small enough for the first load. */
export function useNativeAppPlatform(): NativeAppPlatform | null {
  const electron = useElectronAPI() !== null;
  if (electron || typeof navigator === 'undefined') return null;
  return detectNativeAppPlatform({ userAgent: navigator.userAgent, platform: navigator.platform });
}
