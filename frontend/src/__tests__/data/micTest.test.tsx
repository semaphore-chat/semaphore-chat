/**
 * The settings section's microphone test (`data/micTest`): the capture and its AudioContext are released when the
 * meter stops — including when the analyser setup throws after the context was made.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { renderHook, waitFor } from '@testing-library/react';

import { useMicTest } from '../../data/micTest';

const instances: FakeAudioContext[] = [];
const tracks = [{ stop: vi.fn() }];

class FakeAnalyser {
  fftSize = 0;
  smoothingTimeConstant = 0;
  frequencyBinCount = 32;
  connect = vi.fn();
  getByteFrequencyData = (data: Uint8Array): void => {
    data.fill(0);
  };
}

class FakeAudioContext {
  createAnalyser = () => new FakeAnalyser();
  createMediaStreamSource = (): never => {
    throw new Error('no stream source');
  };
  close = vi.fn(async () => undefined);

  constructor() {
    instances.push(this);
  }
}

beforeEach(() => {
  vi.clearAllMocks();
  instances.length = 0;
  Object.defineProperty(navigator, 'mediaDevices', {
    configurable: true,
    value: { getUserMedia: vi.fn(async () => ({ getTracks: () => tracks }) as unknown as MediaStream) },
  });
  Object.defineProperty(globalThis, 'AudioContext', { configurable: true, value: FakeAudioContext });
});

afterEach(() => {
  Object.defineProperty(navigator, 'mediaDevices', { configurable: true, value: undefined });
  delete (globalThis as { AudioContext?: unknown }).AudioContext;
});

describe('useMicTest', () => {
  it('closes the AudioContext when the analyser setup throws', async () => {
    const { result, unmount } = renderHook(() => useMicTest(true, true));
    await waitFor(() => expect(result.current.failed).toBe(true));
    expect(instances).toHaveLength(1);

    unmount();
    expect(instances[0].close).toHaveBeenCalledTimes(1);
    expect(tracks[0].stop).toHaveBeenCalledTimes(1);
  });
});
