/**
 * The call's microphone level (`data/micLevel`): the published local mic track through an AnalyserNode, and the
 * analysis lifetime — closed on unmount, when the overlay closes, and never touching the track itself.
 */
import { afterEach, beforeEach, describe, expect, it, vi, type Mock } from 'vitest';
import { act, renderHook } from '@testing-library/react';

const m = vi.hoisted(() => ({ state: {} as Record<string, unknown>, room: {} as Record<string, unknown> }));

vi.mock('../../hooks/useVoiceConnection', () => ({ useVoiceConnection: () => ({ state: m.state, actions: {} }) }));

import { useMicLevel } from '../../data/micLevel';

/** An analyser that hears full-scale energy on every bin (a level of 100). */
class FakeAnalyser {
  fftSize = 256;
  frequencyBinCount = 32;
  context = { sampleRate: 48000 };
  connect = vi.fn();
  disconnect = vi.fn();
  getByteFrequencyData = (data: Uint8Array): void => {
    data.fill(255);
  };
}

const opened: Array<{ close: Mock; analyser: FakeAnalyser; source: { connect: Mock; disconnect: Mock } }> = [];

class FakeAudioContext {
  createAnalyser = (): FakeAnalyser => {
    const analyser = new FakeAnalyser();
    const entry = {
      close: vi.fn(async () => undefined),
      analyser,
      source: { connect: vi.fn(), disconnect: vi.fn() },
    };
    opened.push(entry);
    return analyser;
  };
  createMediaStreamSource = () => opened[opened.length - 1].source;
  close = (): Promise<void> => opened[opened.length - 1].close();
}

let mic: MediaStreamTrack;

function room(): Record<string, unknown> {
  return {
    localParticipant: {
      getTrackPublication: vi.fn(() => ({ isMuted: false, track: { mediaStreamTrack: mic } })),
    },
    on: vi.fn(),
    off: vi.fn(),
  };
}

beforeEach(() => {
  vi.useFakeTimers();
  opened.length = 0;
  mic = { kind: 'audio', enabled: true } as unknown as MediaStreamTrack;
  m.room = room();
  m.state = { isConnected: true, room: m.room };
  Object.defineProperty(globalThis, 'AudioContext', { configurable: true, value: FakeAudioContext });
  Object.defineProperty(globalThis, 'MediaStream', {
    configurable: true,
    value: class {
      constructor(public readonly tracks: MediaStreamTrack[]) {}
    },
  });
});

afterEach(() => {
  vi.useRealTimers();
  delete (globalThis as { AudioContext?: unknown }).AudioContext;
});

describe('useMicLevel', () => {
  it('reads the published mic level while active', async () => {
    const { result } = renderHook(() => useMicLevel(true));
    expect(result.current).toBe(0);
    await act(async () => {
      vi.advanceTimersByTime(60);
    });
    expect(result.current).toBe(100);
  });

  it('opens nothing while inactive', () => {
    renderHook(() => useMicLevel(false));
    expect(opened).toHaveLength(0);
  });

  it('closes the context on unmount, and never stops the track', async () => {
    const stop = vi.fn();
    mic = { kind: 'audio', enabled: true, stop } as unknown as MediaStreamTrack;
    const { unmount } = renderHook(() => useMicLevel(true));
    await act(async () => {
      vi.advanceTimersByTime(60);
    });
    expect(opened).toHaveLength(1);
    unmount();
    expect(opened[0].close).toHaveBeenCalledTimes(1);
    expect(opened[0].analyser.disconnect).toHaveBeenCalledTimes(1);
    expect(opened[0].source.disconnect).toHaveBeenCalledTimes(1);
    expect(stop).not.toHaveBeenCalled();
    // The closed context is no longer sampled.
    opened[0].analyser.getByteFrequencyData = vi.fn();
    await act(async () => {
      vi.advanceTimersByTime(200);
    });
    expect(opened[0].analyser.getByteFrequencyData).not.toHaveBeenCalled();
  });

  it('closes the context when the panel closes, and says 0', async () => {
    const { result, rerender } = renderHook(({ active }) => useMicLevel(active), { initialProps: { active: true } });
    await act(async () => {
      vi.advanceTimersByTime(60);
    });
    expect(result.current).toBe(100);
    rerender({ active: false });
    expect(opened[0].close).toHaveBeenCalledTimes(1);
    expect(result.current).toBe(0);
  });

  it('is 0 with no published microphone', async () => {
    m.state = {
      isConnected: true,
      room: { localParticipant: { getTrackPublication: () => undefined }, on: vi.fn(), off: vi.fn() },
    };
    const { result } = renderHook(() => useMicLevel(true));
    await act(async () => {
      vi.advanceTimersByTime(60);
    });
    expect(result.current).toBe(0);
    expect(opened).toHaveLength(0);
  });
});
