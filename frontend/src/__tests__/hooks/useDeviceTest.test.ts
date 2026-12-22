/**
 * The classic settings panel's microphone and camera tests: each owns its capture, and nothing stays open after its
 * test is stopped or the panel goes away, however late the device answers.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, renderHook } from '@testing-library/react';

import { useDeviceTest } from '../../hooks/useDeviceTest';

vi.mock('../../utils/logger', () => ({ logger: { info: vi.fn(), warn: vi.fn(), error: vi.fn() } }));

interface Request {
  constraints: MediaStreamConstraints;
  stop: ReturnType<typeof vi.fn>;
  /** The device finishes opening. */
  open(): Promise<void>;
}

let requests: Request[] = [];

/** One track, of the kind that was asked for. */
const fakeStream = (constraints: MediaStreamConstraints, stop: () => void) => {
  const track = { stop };
  return {
    getTracks: () => [track],
    getAudioTracks: () => (constraints.audio ? [track] : []),
    getVideoTracks: () => (constraints.video ? [track] : []),
  } as unknown as MediaStream;
};

class FakeAudioContext {
  createAnalyser = () => ({
    context: { sampleRate: 48_000 },
    frequencyBinCount: 32,
    getByteFrequencyData: () => undefined,
  });
  createMediaStreamSource = () => ({ connect: () => undefined });
  close = async () => undefined;
}

const getUserMedia = vi.fn((constraints: MediaStreamConstraints) => {
  const stop = vi.fn();
  return new Promise<MediaStream>((resolve) => {
    requests.push({
      constraints,
      stop,
      open: async () => {
        await act(async () => resolve(fakeStream(constraints, stop)));
      },
    });
  });
});

beforeEach(() => {
  requests = [];
  getUserMedia.mockClear();
  Object.defineProperty(navigator, 'mediaDevices', { configurable: true, value: { getUserMedia } });
  vi.stubGlobal('AudioContext', FakeAudioContext);
});

afterEach(() => {
  vi.unstubAllGlobals();
  Object.defineProperty(navigator, 'mediaDevices', { configurable: true, value: undefined });
});

const video = document.createElement('video');
const videoRef = { current: video };
const constraintsFor = (deviceId: string) => () => ({ deviceId: { exact: deviceId } });

const setup = () => {
  const mic1 = constraintsFor('mic-1');
  const cam1 = constraintsFor('cam-1');
  return renderHook(
    (props: { getAudioConstraints: () => MediaTrackConstraints }) =>
      useDeviceTest({ videoRef, getVideoConstraints: cam1, ...props }),
    { initialProps: { getAudioConstraints: mic1 } },
  );
};

describe('useDeviceTest', () => {
  it('runs both tests at once, and stopping each stops its own capture', async () => {
    const { result } = setup();
    act(() => {
      result.current.testAudioInput();
    });
    act(() => {
      result.current.testVideoInput();
    });
    const [mic, camera] = requests;
    await mic.open();
    await camera.open();

    act(() => {
      result.current.testAudioInput();
    });
    expect(result.current.testingAudio).toBe(false);
    expect(mic.stop).toHaveBeenCalled();
    expect(camera.stop).not.toHaveBeenCalled();

    act(() => {
      result.current.testVideoInput();
    });
    expect(camera.stop).toHaveBeenCalled();
    expect(video.srcObject).toBeNull();
  });

  it('stops both captures on unmount', async () => {
    const { result, unmount } = setup();
    act(() => {
      result.current.testVideoInput();
    });
    act(() => {
      result.current.testAudioInput();
    });
    for (const request of requests) await request.open();

    unmount();
    expect(requests).toHaveLength(2);
    for (const request of requests) expect(request.stop).toHaveBeenCalled();
  });

  it('stops a capture that only opens after its test was stopped', async () => {
    const { result } = setup();
    act(() => {
      result.current.testAudioInput();
    });
    act(() => {
      result.current.testVideoInput();
    });
    act(() => {
      result.current.stopAudioTest();
    });
    act(() => {
      result.current.stopVideoTest();
    });

    for (const request of requests) await request.open();
    expect(requests).toHaveLength(2);
    for (const request of requests) expect(request.stop).toHaveBeenCalled();
  });

  it('stops a capture that only opens after the panel closed', async () => {
    const { result, unmount } = setup();
    act(() => {
      result.current.testAudioInput();
    });
    act(() => {
      result.current.testVideoInput();
    });
    unmount();

    for (const request of requests) await request.open();
    expect(requests).toHaveLength(2);
    for (const request of requests) expect(request.stop).toHaveBeenCalled();
  });

  it('moves a running microphone test to the newly chosen device', async () => {
    const { result, rerender } = setup();
    act(() => {
      result.current.testAudioInput();
    });
    await requests[0].open();

    rerender({ getAudioConstraints: constraintsFor('mic-2') });
    expect(requests[0].stop).toHaveBeenCalled();
    expect(requests[1].constraints.audio).toEqual({ deviceId: { exact: 'mic-2' } });
    await requests[1].open();
    expect(requests[1].stop).not.toHaveBeenCalled();
    expect(result.current.testingAudio).toBe(true);
  });

  it('goes back to "off" when the device cannot be opened', async () => {
    getUserMedia.mockImplementationOnce(() => Promise.reject(new Error('denied')));
    const { result } = setup();
    await act(async () => {
      result.current.testVideoInput();
    });
    expect(result.current.testingVideo).toBe(false);
  });
});
