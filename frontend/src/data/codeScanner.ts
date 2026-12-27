/**
 * The camera looking for a sign-in code. Loaded only when the scan step opens (`data/codeSignIn`), so the camera
 * code and the reader are a chunk of their own.
 *
 * Headless: the screen gives the `<video>`. What is read may hold a secret: it goes to `onText` and nowhere else.
 */
import { decodeQR } from 'qr/decode.js';

export type CameraStatus = 'starting' | 'on' | 'refused' | 'none' | 'busy' | 'failed';

/** At most this often. */
export const SCAN_EVERY_MS = 200;
/** The longest side handed to the reader: enough for this small code, cheap enough for a phone. */
const MAX_SIDE = 800;

function failure(error: unknown): CameraStatus {
  switch ((error as { name?: unknown } | null)?.name) {
    case 'NotAllowedError':
    case 'SecurityError':
      return 'refused';
    case 'NotFoundError':
    case 'OverconstrainedError':
      return 'none';
    case 'NotReadableError':
    case 'AbortError':
      return 'busy';
    default:
      return 'failed';
  }
}

/**
 * Opens the back camera into `video` and reads it until `onText` answers true. While the page is hidden the
 * camera is closed. Returns the function that stops it for good.
 */
export function startScanner(
  video: HTMLVideoElement,
  onText: (text: string) => boolean,
  onStatus: (status: CameraStatus) => void,
): () => void {
  let stopped = false;
  /** Changes with every open and close, so a camera that answers late is closed again. */
  let turn = 0;
  let stream: MediaStream | null = null;
  let timer: ReturnType<typeof setTimeout> | undefined;
  const canvas = document.createElement('canvas');

  const release = () => {
    turn += 1;
    clearTimeout(timer);
    stream?.getTracks().forEach((track) => track.stop());
    stream = null;
    video.srcObject = null;
  };

  const stop = () => {
    stopped = true;
    document.removeEventListener('visibilitychange', onVisibility);
    release();
  };

  const look = () => {
    const { videoWidth: width, videoHeight: height } = video;
    const context = width && height ? canvas.getContext('2d', { willReadFrequently: true }) : null;
    if (context) {
      const scale = Math.min(1, MAX_SIDE / Math.max(width, height));
      canvas.width = Math.round(width * scale);
      canvas.height = Math.round(height * scale);
      context.drawImage(video, 0, 0, canvas.width, canvas.height);
      let text: string | null = null;
      try {
        text = decodeQR(context.getImageData(0, 0, canvas.width, canvas.height));
      } catch {
        // No code in this frame. The message could quote one: nothing is reported.
      }
      if (text !== null && onText(text)) {
        stop();
        return;
      }
    }
    timer = setTimeout(look, SCAN_EVERY_MS);
  };

  const open = async () => {
    release();
    const mine = turn;
    if (document.visibilityState === 'hidden') return;
    onStatus('starting');
    try {
      const next = await navigator.mediaDevices.getUserMedia({
        audio: false,
        video: { facingMode: { ideal: 'environment' }, width: { ideal: 1280 }, height: { ideal: 720 } },
      });
      if (stopped || mine !== turn) {
        next.getTracks().forEach((track) => track.stop());
        return;
      }
      stream = next;
      video.muted = true;
      video.srcObject = next;
      // Refused autoplay leaves the picture still; the frames are read all the same.
      await video.play()?.catch(() => undefined);
      if (stopped || mine !== turn) return;
      onStatus('on');
      timer = setTimeout(look, SCAN_EVERY_MS);
    } catch (error) {
      if (!stopped && mine === turn) onStatus(failure(error));
    }
  };

  function onVisibility() {
    if (document.visibilityState === 'hidden') release();
    else if (!stream) void open();
  }

  document.addEventListener('visibilitychange', onVisibility);
  void open();
  return stop;
}
