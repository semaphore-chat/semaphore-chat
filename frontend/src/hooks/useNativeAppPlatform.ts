import { detectNativeAppPlatform, type NativeAppPlatform } from '../utils/nativeAppPlatform';

/** Which native app this device could use: null where there is none. Small enough for the first load. */
export function useNativeAppPlatform(): NativeAppPlatform | null {
  if (typeof navigator === 'undefined') return null;
  return detectNativeAppPlatform({ userAgent: navigator.userAgent, platform: navigator.platform });
}
