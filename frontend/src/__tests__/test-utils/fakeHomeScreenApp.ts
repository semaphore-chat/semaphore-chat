import { vi } from 'vitest';

export const IPHONE_UA =
  'Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Mobile/15E148';
export const MAC_UA =
  'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Safari/605.1.15';
export const MAC_CHROME_UA =
  'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0.0.0 Safari/537.36';
export const ANDROID_UA =
  'Mozilla/5.0 (Linux; Android 10; K) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0.0.0 Mobile Safari/537.36';

export interface FakeDevice {
  userAgent?: string;
  /** Opened from the Home Screen (or installed), not in a browser tab. */
  installed?: boolean;
  maxTouchPoints?: number;
}

/**
 * Make this jsdom look like a device; by default an iPhone's Home Screen app.
 * @returns A function that puts jsdom back
 */
export function fakeHomeScreenApp({
  userAgent = IPHONE_UA,
  installed = true,
  maxTouchPoints = 5,
}: FakeDevice = {}): () => void {
  const ua = vi.spyOn(navigator, 'userAgent', 'get').mockReturnValue(userAgent);
  Object.defineProperty(navigator, 'standalone', { value: installed, configurable: true });
  Object.defineProperty(navigator, 'maxTouchPoints', { value: maxTouchPoints, configurable: true });
  return () => {
    ua.mockRestore();
    delete (navigator as { standalone?: boolean }).standalone;
    delete (navigator as { maxTouchPoints?: number }).maxTouchPoints;
  };
}
