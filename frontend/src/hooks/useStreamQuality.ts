/**
 * The quality label of an arriving video: its size from the `<video>` element's picture, its frame rate from the
 * track's stats. Read every `QUALITY_INTERVAL_MS`, and only while the element is on screen and the page shown.
 */
import { useEffect, useState } from 'react';
import { streamQualityLabel } from '../utils/streamQualityLabel';

export const QUALITY_INTERVAL_MS = 2000;

interface StatsTrack {
  getRTCStatsReport?: () => Promise<RTCStatsReport | undefined>;
}

/** The arriving video's frames per second, or null when the stats do not say. */
export async function readFrameRate(track: unknown): Promise<number | null> {
  const source = track as StatsTrack;
  if (typeof source.getRTCStatsReport !== 'function') return null;
  try {
    let fps: number | null = null;
    (await source.getRTCStatsReport())?.forEach((stat: { type?: string; kind?: string; framesPerSecond?: number }) => {
      if (stat.type === 'inbound-rtp' && stat.kind === 'video' && typeof stat.framesPerSecond === 'number') {
        fps = stat.framesPerSecond;
      }
    });
    return fps;
  } catch {
    return null;
  }
}

/** Null when `track` or `element` is null (not wanted), and until there is a picture. */
export function useStreamQuality(element: HTMLVideoElement | null, track: unknown): string | null {
  const [label, setLabel] = useState<string | null>(null);
  useEffect(() => {
    setLabel(null);
    if (element === null || !track) return;
    let visible = typeof IntersectionObserver !== 'function';
    let live = true;
    const read = async () => {
      if (!visible || document.visibilityState === 'hidden') return;
      const fps = await readFrameRate(track);
      if (live) setLabel(streamQualityLabel(element.videoWidth, element.videoHeight, fps));
    };
    const observer =
      typeof IntersectionObserver === 'function'
        ? new IntersectionObserver((entries) => {
            // A batch is in order of time: only the last entry says where the element is now.
            const seen = entries[entries.length - 1]?.isIntersecting ?? false;
            const appeared = seen && !visible;
            visible = seen;
            if (appeared) void read();
          })
        : null;
    observer?.observe(element);
    // The first picture, so the label does not wait a whole interval for it.
    const onPicture = () => void read();
    element.addEventListener('loadedmetadata', onPicture);
    void read();
    const timer = setInterval(() => void read(), QUALITY_INTERVAL_MS);
    return () => {
      live = false;
      clearInterval(timer);
      observer?.disconnect();
      element.removeEventListener('loadedmetadata', onPicture);
    };
  }, [element, track]);
  return label;
}
