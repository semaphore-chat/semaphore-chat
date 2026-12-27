import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { SCAN_EVERY_MS, startScanner } from '../../data/codeScanner';

const decode = vi.fn<() => string>();
vi.mock('qr/decode.js', () => ({ decodeQR: () => decode() }));

function camera() {
  const tracks: { stop: ReturnType<typeof vi.fn> }[] = [];
  const getUserMedia = vi.fn(async () => {
    const track = { stop: vi.fn() };
    tracks.push(track);
    return { getTracks: () => [track] } as unknown as MediaStream;
  });
  Object.defineProperty(navigator, 'mediaDevices', { configurable: true, value: { getUserMedia } });
  return { tracks, getUserMedia };
}

function video(): HTMLVideoElement {
  const element = document.createElement('video');
  Object.defineProperties(element, {
    videoWidth: { value: 1280 },
    videoHeight: { value: 720 },
    srcObject: { writable: true, value: null },
  });
  element.play = vi.fn(async () => undefined);
  return element;
}

const hide = (state: 'hidden' | 'visible') => {
  Object.defineProperty(document, 'visibilityState', { configurable: true, value: state });
  document.dispatchEvent(new Event('visibilitychange'));
};

let stop: (() => void) | undefined;

beforeEach(() => {
  vi.useFakeTimers();
  decode.mockReset().mockImplementation(() => {
    throw new Error('no code');
  });
  vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockReturnValue({
    drawImage: vi.fn(),
    getImageData: () => ({ width: 1, height: 1, data: new Uint8ClampedArray(4) }),
  } as unknown as CanvasRenderingContext2D);
});

afterEach(() => {
  stop?.();
  hide('visible');
  vi.useRealTimers();
  vi.restoreAllMocks();
});

describe('startScanner', () => {
  it('asks for the back camera, without sound, and reads until a text is taken', async () => {
    const { tracks, getUserMedia } = camera();
    const statuses: string[] = [];
    const onText = vi.fn((text: string) => text === 'ours');
    stop = startScanner(video(), onText, (status) => statuses.push(status));
    await vi.advanceTimersByTimeAsync(SCAN_EVERY_MS);
    expect(getUserMedia).toHaveBeenCalledWith(
      expect.objectContaining({ audio: false, video: expect.objectContaining({ facingMode: { ideal: 'environment' } }) }),
    );
    expect(statuses).toEqual(['starting', 'on']);

    decode.mockReturnValue('theirs');
    await vi.advanceTimersByTimeAsync(SCAN_EVERY_MS);
    expect(tracks[0].stop).not.toHaveBeenCalled();

    decode.mockReturnValue('ours');
    await vi.advanceTimersByTimeAsync(SCAN_EVERY_MS);
    expect(tracks[0].stop).toHaveBeenCalled();
    const reads = decode.mock.calls.length;
    await vi.advanceTimersByTimeAsync(10 * SCAN_EVERY_MS);
    expect(decode.mock.calls.length).toBe(reads);
  });

  it('stops the camera when stopped', async () => {
    const { tracks } = camera();
    const stopScanner = startScanner(video(), () => false, () => undefined);
    await vi.advanceTimersByTimeAsync(SCAN_EVERY_MS);
    stopScanner();
    expect(tracks[0].stop).toHaveBeenCalled();
  });

  it('closes a camera that answers after the stop', async () => {
    const { tracks } = camera();
    startScanner(video(), () => false, () => undefined)();
    await vi.advanceTimersByTimeAsync(0);
    expect(tracks[0].stop).toHaveBeenCalled();
  });

  it('closes while the page is hidden and opens again on return', async () => {
    const { tracks, getUserMedia } = camera();
    stop = startScanner(video(), () => false, () => undefined);
    await vi.advanceTimersByTimeAsync(SCAN_EVERY_MS);
    hide('hidden');
    expect(tracks[0].stop).toHaveBeenCalled();
    const reads = decode.mock.calls.length;
    await vi.advanceTimersByTimeAsync(10 * SCAN_EVERY_MS);
    expect(decode.mock.calls.length).toBe(reads);
    hide('visible');
    await vi.advanceTimersByTimeAsync(0);
    expect(getUserMedia).toHaveBeenCalledTimes(2);
  });

  it.each([
    ['NotAllowedError', 'refused'],
    ['NotFoundError', 'none'],
    ['NotReadableError', 'busy'],
    ['TypeError', 'failed'],
  ])('says what %s means', async (name, status) => {
    const { getUserMedia } = camera();
    getUserMedia.mockRejectedValue(Object.assign(new Error(), { name }));
    const statuses: string[] = [];
    stop = startScanner(video(), () => false, (next) => statuses.push(next));
    await vi.advanceTimersByTimeAsync(0);
    expect(statuses).toEqual(['starting', status]);
  });
});
