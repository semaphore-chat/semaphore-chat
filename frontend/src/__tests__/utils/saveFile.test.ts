import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { saveFile } from '../../utils/saveFile';

const clip = () => Promise.resolve(new Blob(['x'], { type: 'video/mp4' }));
const share = vi.fn();
const linkClick = vi.fn();

function onHomeScreen(on: boolean) {
  Object.defineProperty(navigator, 'standalone', { configurable: true, value: on });
  Object.defineProperty(navigator, 'canShare', { configurable: true, value: () => true });
  Object.defineProperty(navigator, 'share', { configurable: true, value: share });
}

beforeEach(() => {
  share.mockReset().mockResolvedValue(undefined);
  linkClick.mockReset();
  vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(linkClick);
  URL.createObjectURL = vi.fn(() => 'blob:x');
  URL.revokeObjectURL = vi.fn();
});
afterEach(() => {
  vi.restoreAllMocks();
  vi.useRealTimers();
  Reflect.deleteProperty(navigator, 'standalone');
  Reflect.deleteProperty(navigator, 'canShare');
  Reflect.deleteProperty(navigator, 'share');
});

describe('saveFile', () => {
  it('uses a link elsewhere, and keeps its address until the browser has read it', async () => {
    vi.useFakeTimers();
    onHomeScreen(false);
    await saveFile('a', 'clip.mp4', clip);
    expect(linkClick).toHaveBeenCalledTimes(1);
    expect(share).not.toHaveBeenCalled();
    expect(URL.revokeObjectURL).not.toHaveBeenCalled();
    vi.advanceTimersByTime(60_000);
    expect(URL.revokeObjectURL).toHaveBeenCalledWith('blob:x');
  });

  it('opens the share sheet in an app on the Home Screen', async () => {
    onHomeScreen(true);
    expect(await saveFile('a', 'clip.mp4', clip)).toBe('done');
    expect(share.mock.calls[0][0].files[0].name).toBe('clip.mp4');
    expect(linkClick).not.toHaveBeenCalled();
  });

  it('keeps the file when the tap is too long ago, and shares it on the next without fetching', async () => {
    onHomeScreen(true);
    share.mockRejectedValueOnce(Object.assign(new Error('no tap'), { name: 'NotAllowedError' }));
    const fetch = vi.fn(clip);
    expect(await saveFile('b', 'clip.mp4', fetch)).toBe('tap-again');
    expect(await saveFile('b', 'clip.mp4', fetch)).toBe('done');
    expect(fetch).toHaveBeenCalledTimes(1);
    expect(share).toHaveBeenCalledTimes(2);
  });

  it('says nothing about a second tap while the sheet is still open', async () => {
    onHomeScreen(true);
    share.mockRejectedValue(Object.assign(new Error('busy'), { name: 'InvalidStateError' }));
    expect(await saveFile('d', 'clip.mp4', clip)).toBe('done');
  });

  it('can name the file after what arrived', async () => {
    onHomeScreen(true);
    await saveFile('e', (blob) => `replay.${blob.type.split('/')[1]}`, clip);
    expect(share.mock.calls[0][0].files[0].name).toBe('replay.mp4');
  });

  it('says nothing when they close the sheet', async () => {
    onHomeScreen(true);
    share.mockRejectedValue(Object.assign(new Error('closed'), { name: 'AbortError' }));
    expect(await saveFile('c', 'clip.mp4', clip)).toBe('done');
  });
});
