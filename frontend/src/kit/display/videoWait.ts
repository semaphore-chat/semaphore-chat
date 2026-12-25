import { useCallback, useEffect, useRef, useState, type SyntheticEvent } from 'react';

/** A seek or a stall shorter than this shows nothing. */
export const STALL_DELAY_MS = 150;
/**
 * How long a video that is not playing, with no frame, may get no bytes before its wait is over: for a browser that
 * holds loading back until a press without refusing `play()`. A video that was told to play is not paused, so a slow
 * load never ends this way.
 */
export const HELD_BACK_MS = 5_000;
/** How long with no byte before the browser's controls are shown under the wait, so a dead source is not a dead tile. */
export const SILENT_MS = 10_000;

type MediaEvent = SyntheticEvent<HTMLVideoElement>;

/**
 * Plays a `<video>` that has just been given its source, and says whether it has nothing to show (or has stopped to
 * buffer) and whether the browser's controls belong on it yet. Give the element `ref`, `handlers` and `controls`;
 * remount for a new source.
 */
export function useVideoWait() {
  const [waiting, setWaiting] = useState(true);
  // Only ever goes on: a later stall keeps the controls someone may be using.
  const [controls, setControls] = useState(false);
  const element = useRef<HTMLVideoElement | null>(null);
  const stall = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const held = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const silent = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);

  const ref = useCallback((video: HTMLVideoElement | null) => {
    element.current = video;
  }, []);

  const clear = useCallback(() => {
    clearTimeout(stall.current);
    stall.current = undefined;
    clearTimeout(held.current);
    clearTimeout(silent.current);
  }, []);

  /** A frame, an error, or playback held back: the wait is over and there is something to press. */
  const done = useCallback(() => {
    clear();
    setWaiting(false);
    setControls(true);
  }, [clear]);

  // Both are re-armed by every sign of bytes arriving.
  const armHeld = useCallback(
    (video: HTMLVideoElement) => {
      clearTimeout(held.current);
      held.current = setTimeout(() => {
        if (video.paused && video.readyState < 2) done();
      }, HELD_BACK_MS);
    },
    [done],
  );
  const armSilent = useCallback(() => {
    clearTimeout(silent.current);
    silent.current = setTimeout(() => setControls(true), SILENT_MS);
  }, []);

  useEffect(() => {
    const video = element.current;
    if (!video) return;
    armHeld(video);
    armSilent();
    // Ours, not the `autoplay` attribute: `paused` is false at once, and a refusal is told. Some engines (and jsdom)
    // return nothing.
    video.play()?.catch((error: unknown) => {
      // Anything else (a new source, an unmount, a source the element will report itself) is not ours to answer.
      if ((error as { name?: unknown } | null)?.name === 'NotAllowedError') done();
    });
    return clear;
  }, [armHeld, armSilent, clear, done]);

  const stalling = () => {
    stall.current ??= setTimeout(() => {
      stall.current = undefined;
      setWaiting(true);
    }, STALL_DELAY_MS);
  };
  const bytes = (event: MediaEvent) => {
    armHeld(event.currentTarget);
    armSilent();
  };

  return {
    ref,
    waiting,
    controls,
    handlers: {
      onLoadedMetadata: bytes,
      onProgress: bytes,
      onSuspend: (event: MediaEvent) => armHeld(event.currentTarget),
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
