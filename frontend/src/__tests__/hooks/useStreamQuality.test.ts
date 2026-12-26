import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, renderHook } from '@testing-library/react';
import { QUALITY_INTERVAL_MS, useStreamQuality } from '../../hooks/useStreamQuality';

let onScreen: (...visible: boolean[]) => void;

beforeEach(() => {
  vi.useFakeTimers();
  vi.stubGlobal(
    'IntersectionObserver',
    class {
      constructor(callback: (entries: { isIntersecting: boolean }[]) => void) {
        onScreen = (...visible) => callback(visible.map((isIntersecting) => ({ isIntersecting })));
      }
      observe() {}
      disconnect() {}
    },
  );
});
afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

const video = (width: number, height: number) => {
  const element = document.createElement('video');
  Object.defineProperty(element, 'videoWidth', { configurable: true, get: () => width });
  Object.defineProperty(element, 'videoHeight', { configurable: true, get: () => height });
  return element;
};

const trackWith = (fps: number | undefined) => ({
  getRTCStatsReport: vi.fn(async () => new Map([['in', { type: 'inbound-rtp', kind: 'video', framesPerSecond: fps }]])),
});

const tick = (ms = 0) => act(() => vi.advanceTimersByTimeAsync(ms));

describe('useStreamQuality', () => {
  it('reads nothing until the video is on screen, then at most every interval', async () => {
    const track = trackWith(60);
    const element = video(1920, 1080);
    const { result } = renderHook(() => useStreamQuality(element, track));
    await tick(QUALITY_INTERVAL_MS * 3);
    expect(track.getRTCStatsReport).not.toHaveBeenCalled();
    expect(result.current).toBeNull();

    onScreen(true);
    await tick();
    expect(result.current).toBe('1080p 60');
    expect(track.getRTCStatsReport).toHaveBeenCalledTimes(1);
    await tick(QUALITY_INTERVAL_MS - 1);
    expect(track.getRTCStatsReport).toHaveBeenCalledTimes(1);
    await tick(1);
    expect(track.getRTCStatsReport).toHaveBeenCalledTimes(2);

    onScreen(false);
    await tick(QUALITY_INTERVAL_MS * 3);
    expect(track.getRTCStatsReport).toHaveBeenCalledTimes(2);
  });

  it('shows the size alone while the stats give no frame rate, and stops when unmounted', async () => {
    const track = trackWith(undefined);
    const element = video(3840, 2160);
    const { result, unmount } = renderHook(() => useStreamQuality(element, track));
    onScreen(true);
    await tick();
    expect(result.current).toBe('4K');
    const calls = track.getRTCStatsReport.mock.calls.length;
    unmount();
    await tick(QUALITY_INTERVAL_MS * 3);
    expect(track.getRTCStatsReport).toHaveBeenCalledTimes(calls);
  });

  it('takes the last of a batch: scrolled in and out again, it reads nothing', async () => {
    const track = trackWith(60);
    const element = video(1920, 1080);
    renderHook(() => useStreamQuality(element, track));
    onScreen(true, false);
    await tick(QUALITY_INTERVAL_MS * 3);
    expect(track.getRTCStatsReport).not.toHaveBeenCalled();
  });

  it('is nothing with no element', () => {
    const { result } = renderHook(() => useStreamQuality(null, trackWith(60)));
    expect(result.current).toBeNull();
  });
});
