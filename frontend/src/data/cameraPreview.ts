/**
 * The settings section's camera preview (C4 U1b): while `active`, it opens the chosen camera with
 * `getUserMedia({ audio: false, video })` and stops that capture when the toggle goes off, the camera changes or
 * the section unmounts. It opens nothing on mount, so visiting Voice & video never asks for the camera by itself.
 *
 * Headless: no UI imports (see the `src/data` lint block in eslint.config.js).
 */
import { useEffect, useState } from 'react';

export interface CameraPreview {
  /** The preview's capture, or null while off or before the camera answers. */
  stream: MediaStream | null;
  /** getUserMedia failed: the section shows why there is no picture. */
  failed: boolean;
}

/** `choice`: a device id, full constraints (keep their identity stable), or null for any camera. */
export function useCameraPreview(active: boolean, choice: string | MediaTrackConstraints | null): CameraPreview {
  const [stream, setStream] = useState<MediaStream | null>(null);
  const [failed, setFailed] = useState(false);

  useEffect(() => {
    setFailed(false);
    setStream(null);
    if (!active) return;

    let cancelled = false;
    let capture: MediaStream | null = null;

    void (async () => {
      const devices = typeof navigator === 'undefined' ? undefined : navigator.mediaDevices;
      if (devices === undefined || typeof devices.getUserMedia !== 'function') {
        if (!cancelled) setFailed(true);
        return;
      }
      try {
        const video: MediaTrackConstraints | true =
          typeof choice === 'string' ? { deviceId: { exact: choice } } : (choice ?? true);
        const next = await devices.getUserMedia({ audio: false, video });
        if (cancelled) {
          for (const track of next.getTracks()) track.stop();
          return;
        }
        capture = next;
        setStream(next);
      } catch {
        if (!cancelled) setFailed(true);
      }
    })();

    return () => {
      cancelled = true;
      if (capture !== null) for (const track of capture.getTracks()) track.stop();
    };
  }, [active, choice]);

  return { stream, failed };
}
