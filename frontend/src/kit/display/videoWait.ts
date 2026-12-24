import { useCallback, useEffect, useRef, useState, type SyntheticEvent } from 'react';

/** A seek or a stall shorter than this shows nothing. */
export const STALL_DELAY_MS = 150;
/**
 * How long a paused video with no frame may get no bytes before its wait is over: the browser is holding it back
 * until a press (iOS Safari), and its own Play must show.
 */
export const HELD_BACK_MS = 5_000;

type MediaEvent = SyntheticEvent<HTMLVideoElement>;

/**
 * Whether a `<video>` that has just been given its source has nothing to show, or has stopped to buffer. Put the
 * handlers on the element; start a new element (or remount) for a new source.
 */
export function useVideoWait() {
  const [waiting, setWaiting] = useState(true);
  const stall = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const held = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);

  const clear = useCallback(() => {
    clearTimeout(stall.current);
    stall.current = undefined;
    clearTimeout(held.current);
  }, []);
  useEffect(() => clear, [clear]);

  const done = () => {
    clear();
    setWaiting(false);
  };
  const stalling = () => {
    clearTimeout(held.current);
    stall.current ??= setTimeout(() => setWaiting(true), STALL_DELAY_MS);
  };
  // Re-armed by every sign of bytes arriving, so a slow download keeps its wait.
  const mayBeHeld = (event: MediaEvent) => {
    const video = event.currentTarget;
    clearTimeout(held.current);
    held.current = setTimeout(() => {
      if (video.paused && video.readyState < 2) setWaiting(false);
    }, HELD_BACK_MS);
  };

  return {
    waiting,
    handlers: {
      onLoadedMetadata: mayBeHeld,
      onSuspend: mayBeHeld,
      onProgress: mayBeHeld,
      // The network is still trying.
      onStalled: () => clearTimeout(held.current),
      onWaiting: stalling,
      onSeeking: stalling,
      onLoadedData: done,
      onCanPlay: done,
      onSeeked: done,
      onPlaying: done,
      onError: done,
    },
  };
}
