import { useEffect, useRef } from 'react';

interface UseBackgroundVoiceKeepAliveParams {
  isConnected: boolean;
}

/**
 * Prevents the browser from suspending the tab while the user is connected to
 * a voice channel: it holds a Web Lock (`navigator.locks`), which tells Chrome
 * not to freeze/discard the tab.
 */
export function useBackgroundVoiceKeepAlive({ isConnected }: UseBackgroundVoiceKeepAliveParams) {
  const lockReleaseRef = useRef<(() => void) | null>(null);

  useEffect(() => {
    if (!isConnected) return;

    // --- Web Lock ---
    if (typeof navigator !== 'undefined' && 'locks' in navigator) {
      try {
        const controller = new AbortController();

        navigator.locks.request(
          'semaphore-voice-active',
          { signal: controller.signal },
          () => new Promise<void>((resolve) => {
            // Store the resolve function — calling it releases the lock
            lockReleaseRef.current = resolve;
          }),
        ).catch(() => {
          // AbortError is expected when we release via controller.abort()
        });

        // Store abort as an alternative release mechanism
        const prevRelease = lockReleaseRef.current;
        lockReleaseRef.current = () => {
          prevRelease?.();
          controller.abort();
        };
      } catch {
        // Web Locks API not available — not critical
      }
    }

    return () => {
      // Release Web Lock
      if (lockReleaseRef.current) {
        lockReleaseRef.current();
        lockReleaseRef.current = null;
      }
    };
  }, [isConnected]);
}
