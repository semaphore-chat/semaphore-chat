/**
 * The settings section's microphone test (C4 U1b), ported from the old page's `useDeviceTest`: while `active`, it
 * opens the microphone with `getUserMedia({ audio, video: false })`, reads its voice-band level
 * (`computeVoiceLevel`, the meter's 0–100 scale), and closes the AudioContext and stops the capture when `active`
 * turns false or the hook unmounts. It opens nothing until asked, and never touches a call's own microphone.
 *
 * Headless: no UI imports (see the `src/data` lint block in eslint.config.js).
 */
import { useEffect, useState } from 'react';
import { computeVoiceLevel } from '../utils/audioLevel';

/** A live meter's reading, and whether the microphone could not be opened. */
export interface MicTest {
  /** The voice-band level, 0–100; 0 while off or before the first frame. */
  level: number;
  /** getUserMedia or the AudioContext failed: the section shows why the meter is empty. */
  failed: boolean;
}

export function useMicTest(active: boolean, constraints: MediaStreamConstraints['audio']): MicTest {
  const [level, setLevel] = useState(0);
  const [failed, setFailed] = useState(false);

  useEffect(() => {
    setFailed(false);
    setLevel(0);
    if (!active) return;

    let cancelled = false;
    let capture: MediaStream | null = null;
    let context: AudioContext | null = null;
    let frame: number | null = null;

    void (async () => {
      const devices = typeof navigator === 'undefined' ? undefined : navigator.mediaDevices;
      if (devices === undefined || typeof devices.getUserMedia !== 'function') {
        if (!cancelled) setFailed(true);
        return;
      }
      try {
        const stream = await devices.getUserMedia({ audio: constraints, video: false });
        if (cancelled) {
          for (const track of stream.getTracks()) track.stop();
          return;
        }
        capture = stream;
        const AudioContextCtor = globalThis.AudioContext;
        // Tests and unusual browsers may have no Web Audio; the capture still stops with the hook.
        if (typeof AudioContextCtor !== 'function') return;
        const audioContext = new AudioContextCtor();
        // Assigned at once: a throw in the analyser setup below still closes it in the cleanup.
        context = audioContext;
        const analyser = audioContext.createAnalyser();
        analyser.fftSize = 256;
        analyser.smoothingTimeConstant = 0.5;
        audioContext.createMediaStreamSource(stream).connect(analyser);
        const data = new Uint8Array(analyser.frequencyBinCount);
        const update = () => {
          if (cancelled) return;
          setLevel(computeVoiceLevel(analyser, data));
          frame = requestAnimationFrame(update);
        };
        update();
      } catch {
        if (!cancelled) setFailed(true);
      }
    })();

    return () => {
      cancelled = true;
      if (frame !== null) cancelAnimationFrame(frame);
      if (context !== null) context.close().catch(() => undefined);
      if (capture !== null) for (const track of capture.getTracks()) track.stop();
    };
  }, [active, constraints]);

  return { level, failed };
}
