import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { renderHook, act } from '@testing-library/react';
import { createTestWrapper, createTestQueryClient } from '../test-utils';

// --- Mock Web Audio API ---
let audioLevel = 0;
const mockAudioContextClose = vi.fn();

const mockAnalyser = {
  fftSize: 256,
  smoothingTimeConstant: 0,
  frequencyBinCount: 128,
  context: { sampleRate: 48000 },
  getByteFrequencyData(arr: Uint8Array) {
    const byteVal = Math.round((audioLevel / 100) * 255);
    // Fill voice-frequency bins (0-21 at 48kHz/256 fftSize) with the test level;
    // higher bins get near-zero to mimic real speech spectrum.
    const voiceBins = Math.ceil(4000 / (48000 / 256)); // ~22
    for (let i = 0; i < arr.length; i++) {
      arr[i] = i < voiceBins ? byteVal : 0;
    }
  },
  connect: vi.fn(),
};

class MockAudioContext {
  createAnalyser() { return mockAnalyser; }
  createMediaStreamSource() { return { connect: vi.fn() }; }
  close() { mockAudioContextClose(); }
}

vi.stubGlobal('AudioContext', MockAudioContext);
vi.stubGlobal('MediaStream', class { constructor() { /* noop */ } });

// --- Mock requestAnimationFrame (manually controlled) ---
let rafCallbacks: Array<() => void> = [];

function rafStub(cb: () => void) { rafCallbacks.push(cb); return rafCallbacks.length; }

function tickRAF(times = 1) {
  for (let i = 0; i < times; i++) {
    const cbs = [...rafCallbacks];
    rafCallbacks = [];
    cbs.forEach(cb => cb());
  }
}

// --- Mock room ---
type Handler = (...args: unknown[]) => void;
const participantHandlers = new Map<string, Set<Handler>>();
const roomHandlers = new Map<string, Set<Handler>>();

const mockAnalysisTrack = { enabled: true, stop: vi.fn() };
// Like the real MediaStreamTrack.clone(), the clone inherits `enabled`
// from the source track at clone time.
const cloneImpl = () => {
  mockAnalysisTrack.enabled = mockMediaStreamTrack.enabled;
  return mockAnalysisTrack;
};
const mockMediaStreamTrack = {
  enabled: true,
  clone: vi.fn(cloneImpl),
};

const mockMicPublication = {
  source: 'microphone',
  isMuted: false,
  track: { mediaStreamTrack: mockMediaStreamTrack },
};

const mockLocalParticipant = {
  identity: 'user-1',
  // LiveKit's own speaker detection for us (the server's word), read at threshold 0.
  isSpeaking: false,
  getTrackPublication: vi.fn().mockReturnValue(mockMicPublication),
  on: vi.fn((event: string, handler: Handler) => {
    if (!participantHandlers.has(event)) participantHandlers.set(event, new Set());
    participantHandlers.get(event)!.add(handler);
  }),
  off: vi.fn((event: string, handler: Handler) => {
    participantHandlers.get(event)?.delete(handler);
  }),
};

const mockRemoteParticipants = new Map();

const makeRoom = () => ({
  localParticipant: mockLocalParticipant,
  remoteParticipants: mockRemoteParticipants,
  on: vi.fn((event: string, handler: Handler) => {
    if (!roomHandlers.has(event)) roomHandlers.set(event, new Set());
    roomHandlers.get(event)!.add(handler);
  }),
  off: vi.fn(),
});

let currentRoom: ReturnType<typeof makeRoom> | null = makeRoom();

vi.mock('../../hooks/useRoom', () => ({
  useRoom: () => ({ room: currentRoom, setRoom: vi.fn(), getRoom: vi.fn() }),
}));

vi.mock('livekit-client', () => ({
  Track: { Source: { Microphone: 'microphone', Camera: 'camera', ScreenShare: 'screen_share' } },
  Participant: class {},
}));

// --- Mock localStorage ---
let storedSettings: Record<string, unknown> = {};

vi.stubGlobal('localStorage', {
  getItem: vi.fn((key: string) => {
    const val = storedSettings[key];
    return val !== undefined ? JSON.stringify(val) : null;
  }),
  setItem: vi.fn(),
  removeItem: vi.fn(),
});

import { useSpeakingDetection } from '../../hooks/useSpeakingDetection';

describe('useSpeakingDetection', () => {
  // Fake Date and setTimeout but NOT requestAnimationFrame (we control rAF manually)
  const FAKE_TIMER_APIS = [
    'Date', 'setTimeout', 'clearTimeout', 'setInterval', 'clearInterval',
  ] as const;

  beforeEach(() => {
    vi.useFakeTimers({ toFake: [...FAKE_TIMER_APIS] });
    vi.clearAllMocks();
    // Ensure our rAF stub is in place (fake timers may override globals)
    globalThis.requestAnimationFrame = rafStub as unknown as typeof requestAnimationFrame;
    globalThis.cancelAnimationFrame = vi.fn();

    participantHandlers.clear();
    roomHandlers.clear();
    mockRemoteParticipants.clear();
    rafCallbacks = [];
    audioLevel = 0;
    mockMediaStreamTrack.enabled = true;
    mockMediaStreamTrack.clone.mockImplementation(cloneImpl);
    mockAnalysisTrack.enabled = true;
    mockAnalysisTrack.stop.mockClear();
    currentRoom = makeRoom();
    storedSettings = {
      semaphore_voice_settings: {
        inputMode: 'voice_activity',
        voiceActivityThreshold: 25,
      },
    };
    mockMicPublication.isMuted = false;
    mockLocalParticipant.isSpeaking = false;
    mockLocalParticipant.getTrackPublication.mockReturnValue(mockMicPublication);
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  function renderSpeaking() {
    const queryClient = createTestQueryClient();
    return renderHook(() => useSpeakingDetection(), {
      wrapper: createTestWrapper({ queryClient }),
    });
  }

  // ------------------------------------------------------------------
  // Basic speaking indicator
  // ------------------------------------------------------------------

  it('returns empty map when no room', () => {
    currentRoom = null;
    const { result } = renderSpeaking();
    expect(result.current.speakingMap.size).toBe(0);
    expect(result.current.isSpeaking('user-1')).toBe(false);
  });

  it('sets speaking to true immediately when above threshold', () => {
    const { result } = renderSpeaking();
    audioLevel = 50; // Above threshold 25
    act(() => tickRAF(1));
    expect(result.current.isSpeaking('user-1')).toBe(true);
  });

  it('at threshold 0 (the default), follows LiveKit isSpeaking, not the mic noise floor', () => {
    storedSettings = {
      semaphore_voice_settings: { inputMode: 'voice_activity', voiceActivityThreshold: 0 },
    };
    const { result } = renderSpeaking();

    // A mic's noise floor is above 0: it used to light the indicator for the whole call.
    audioLevel = 4;
    act(() => tickRAF(3));
    expect(result.current.isSpeaking('user-1')).toBe(false);
    // The gate still sends it (threshold 0 never shuts on a level above 0).
    expect(mockMediaStreamTrack.enabled).toBe(true);

    mockLocalParticipant.isSpeaking = true;
    act(() => tickRAF(1));
    expect(result.current.isSpeaking('user-1')).toBe(true);

    mockLocalParticipant.isSpeaking = false;
    act(() => tickRAF(1));
    expect(result.current.isSpeaking('user-1')).toBe(false);
  });

  it('at threshold 0, a mute still turns the indicator off at once', () => {
    storedSettings = {
      semaphore_voice_settings: { inputMode: 'voice_activity', voiceActivityThreshold: 0 },
    };
    const { result } = renderSpeaking();
    mockLocalParticipant.isSpeaking = true;
    audioLevel = 50;
    act(() => tickRAF(1));
    expect(result.current.isSpeaking('user-1')).toBe(true);

    mockMicPublication.isMuted = true;
    act(() => tickRAF(1));
    expect(result.current.isSpeaking('user-1')).toBe(false);
  });

  // ------------------------------------------------------------------
  // Hold-open delay (300ms) — indicator AND gate stay in sync
  // ------------------------------------------------------------------

  it('does NOT immediately set speaking to false when level drops', () => {
    const { result } = renderSpeaking();

    audioLevel = 50;
    act(() => tickRAF(1));
    expect(result.current.isSpeaking('user-1')).toBe(true);

    audioLevel = 0;
    act(() => tickRAF(1));
    // Hold-open keeps it true
    expect(result.current.isSpeaking('user-1')).toBe(true);
  });

  it('sets speaking to false after 300ms hold-open delay', () => {
    const { result } = renderSpeaking();

    audioLevel = 50;
    act(() => tickRAF(1));
    expect(result.current.isSpeaking('user-1')).toBe(true);

    audioLevel = 0;
    act(() => tickRAF(1));

    // Advance past 300ms and tick again so the loop re-evaluates
    act(() => {
      vi.advanceTimersByTime(350);
      tickRAF(1);
    });

    expect(result.current.isSpeaking('user-1')).toBe(false);
  });

  it('cancels hold-open if audio rises above threshold again', () => {
    const { result } = renderSpeaking();

    audioLevel = 50;
    act(() => tickRAF(1));
    expect(result.current.isSpeaking('user-1')).toBe(true);

    // Brief dip
    audioLevel = 0;
    act(() => tickRAF(1));

    // Come back above threshold within 300ms
    act(() => vi.advanceTimersByTime(100));
    audioLevel = 50;
    act(() => tickRAF(1));

    // Advance well past where hold-open would have fired
    act(() => {
      vi.advanceTimersByTime(400);
      tickRAF(1);
    });

    expect(result.current.isSpeaking('user-1')).toBe(true);
  });

  // ------------------------------------------------------------------
  // Audio gating — mediaStreamTrack.enabled
  // ------------------------------------------------------------------

  it('gates audio (track.enabled = false) when below threshold after hold-open', () => {
    renderSpeaking();

    audioLevel = 0;
    act(() => tickRAF(1));
    expect(mockMediaStreamTrack.enabled).toBe(true); // Still within hold-open

    act(() => {
      vi.advanceTimersByTime(350);
      tickRAF(1);
    });

    expect(mockMediaStreamTrack.enabled).toBe(false);
  });

  it('opens gate (track.enabled = true) when audio rises above threshold', () => {
    renderSpeaking();

    // Close the gate
    audioLevel = 0;
    act(() => tickRAF(1));
    act(() => {
      vi.advanceTimersByTime(350);
      tickRAF(1);
    });
    expect(mockMediaStreamTrack.enabled).toBe(false);

    // Raise audio above threshold and wait past min close time
    audioLevel = 50;
    act(() => {
      vi.advanceTimersByTime(150);
      tickRAF(1);
    });

    expect(mockMediaStreamTrack.enabled).toBe(true);
  });

  it('keeps gate open when audio hovers between hysteresis thresholds', () => {
    storedSettings = {
      semaphore_voice_settings: {
        inputMode: 'voice_activity',
        voiceActivityThreshold: 30,
      },
    };

    renderSpeaking();

    // Level 28: above close threshold (30-5=25) but below open threshold (30)
    audioLevel = 28;
    act(() => tickRAF(1));

    act(() => {
      vi.advanceTimersByTime(500);
      tickRAF(1);
    });

    expect(mockMediaStreamTrack.enabled).toBe(true);
  });

  // ------------------------------------------------------------------
  // PTT / non-gated mode
  // ------------------------------------------------------------------

  it('does NOT gate audio in push_to_talk mode', () => {
    storedSettings = {
      semaphore_voice_settings: {
        inputMode: 'push_to_talk',
        voiceActivityThreshold: 25,
      },
    };

    renderSpeaking();

    audioLevel = 0;
    act(() => tickRAF(1));
    act(() => {
      vi.advanceTimersByTime(500);
      tickRAF(1);
    });

    expect(mockMediaStreamTrack.enabled).toBe(true);
  });

  it('re-enables track if user switches from VA to PTT mid-session', () => {
    renderSpeaking();

    // Close the gate in VA mode
    audioLevel = 0;
    act(() => tickRAF(1));
    act(() => {
      vi.advanceTimersByTime(350);
      tickRAF(1);
    });
    expect(mockMediaStreamTrack.enabled).toBe(false);

    // Switch to PTT — next tick should re-enable (once settings cache refreshes)
    storedSettings = {
      semaphore_voice_settings: {
        inputMode: 'push_to_talk',
        voiceActivityThreshold: 25,
      },
    };

    // Tick enough frames to trigger settings cache refresh (every 60 frames)
    act(() => tickRAF(60));
    expect(mockMediaStreamTrack.enabled).toBe(true);
  });

  it('does NOT re-enable track on cleanup when user manually muted (gate did not disable)', () => {
    renderSpeaking();

    // Audio is above threshold, gate stays open, track stays enabled
    audioLevel = 50;
    act(() => tickRAF(1));
    expect(mockMediaStreamTrack.enabled).toBe(true);

    // Simulate external code disabling the track (not our gate)
    mockMediaStreamTrack.enabled = false;

    const { unmount } = renderSpeaking();
    unmount();

    // Should NOT re-enable — we didn't disable it, so we shouldn't touch it
    expect(mockMediaStreamTrack.enabled).toBe(false);
  });

  // ------------------------------------------------------------------
  // Mute wins over the VA gate
  // ------------------------------------------------------------------

  it('never re-enables the track while the mic publication is muted, even with loud audio', () => {
    const { result } = renderSpeaking();

    // Simulate LiveKit mute: publication muted, track disabled
    mockMicPublication.isMuted = true;
    mockMediaStreamTrack.enabled = false;

    // Loud audio on the analysis clone — gate must NOT open
    audioLevel = 50;
    act(() => {
      vi.advanceTimersByTime(200);
      tickRAF(5);
    });

    expect(mockMediaStreamTrack.enabled).toBe(false);
    expect(result.current.isSpeaking('user-1')).toBe(false);
  });

  it('flips speaking false immediately on trackMuted and recovers on trackUnmuted', () => {
    const { result } = renderSpeaking();

    // Start speaking
    audioLevel = 50;
    act(() => tickRAF(1));
    expect(result.current.isSpeaking('user-1')).toBe(true);

    // Mute: LiveKit disables the track and fires trackMuted
    mockMicPublication.isMuted = true;
    mockMediaStreamTrack.enabled = false;
    act(() => {
      participantHandlers.get('trackMuted')?.forEach(h => h(mockMicPublication));
    });

    // Indicator drops immediately, no tick needed
    expect(result.current.isSpeaking('user-1')).toBe(false);

    // Ticks while muted must not re-enable the track or the indicator
    act(() => {
      vi.advanceTimersByTime(200);
      tickRAF(5);
    });
    expect(mockMediaStreamTrack.enabled).toBe(false);
    expect(result.current.isSpeaking('user-1')).toBe(false);

    // Unmute: LiveKit re-enables the track and fires trackUnmuted
    mockMicPublication.isMuted = false;
    mockMediaStreamTrack.enabled = true;
    act(() => {
      participantHandlers.get('trackUnmuted')?.forEach(h => h(mockMicPublication));
    });

    // Still loud — speaking and transmitting again
    act(() => tickRAF(1));
    expect(result.current.isSpeaking('user-1')).toBe(true);
    expect(mockMediaStreamTrack.enabled).toBe(true);
  });

  it('closes the gate quickly after unmute when the user is silent', () => {
    const { result } = renderSpeaking();

    // Mute then unmute while silent
    mockMicPublication.isMuted = true;
    mockMediaStreamTrack.enabled = false;
    act(() => {
      participantHandlers.get('trackMuted')?.forEach(h => h(mockMicPublication));
    });

    mockMicPublication.isMuted = false;
    mockMediaStreamTrack.enabled = true;
    act(() => {
      participantHandlers.get('trackUnmuted')?.forEach(h => h(mockMicPublication));
    });

    // Silent: next tick should close the gate (hold-open expired via reset)
    audioLevel = 0;
    act(() => tickRAF(1));
    expect(mockMediaStreamTrack.enabled).toBe(false);
    expect(result.current.isSpeaking('user-1')).toBe(false);
  });

  it('does NOT re-enable the track on unmount when gate closed it and user then muted', () => {
    const { unmount } = renderSpeaking();

    // Gate closes the track (silence past hold-open)
    audioLevel = 0;
    act(() => tickRAF(1));
    act(() => {
      vi.advanceTimersByTime(350);
      tickRAF(1);
    });
    expect(mockMediaStreamTrack.enabled).toBe(false);

    // User mutes before any further tick runs
    mockMicPublication.isMuted = true;

    unmount();

    // Cleanup must not "restore" enabled=true over an active mute
    expect(mockMediaStreamTrack.enabled).toBe(false);
  });

  it('keeps speaking false in push_to_talk mode while muted, even with loud audio', () => {
    storedSettings = {
      semaphore_voice_settings: {
        inputMode: 'push_to_talk',
        voiceActivityThreshold: 25,
      },
    };

    const { result } = renderSpeaking();

    mockMicPublication.isMuted = true;
    mockMediaStreamTrack.enabled = false;

    audioLevel = 50;
    act(() => tickRAF(5));

    expect(result.current.isSpeaking('user-1')).toBe(false);
    expect(mockMediaStreamTrack.enabled).toBe(false);
  });

  it('keeps track disabled and speaking false when muted from a gate-closed state, even with loud audio', () => {
    const { result } = renderSpeaking();

    // Build gate-closed state: silence past the 300ms hold-open,
    // so the GATE wrote enabled=false (gateDisabledTrackRef=true).
    audioLevel = 0;
    act(() => tickRAF(1));
    act(() => {
      vi.advanceTimersByTime(350);
      tickRAF(1);
    });
    expect(mockMediaStreamTrack.enabled).toBe(false);

    // User mutes while the gate has the track closed
    mockMicPublication.isMuted = true;
    act(() => {
      participantHandlers.get('trackMuted')?.forEach(h => h(mockMicPublication));
    });

    // Loud audio while muted must NOT reopen the gate or the indicator
    audioLevel = 50;
    act(() => {
      vi.advanceTimersByTime(200);
      tickRAF(5);
    });

    expect(mockMediaStreamTrack.enabled).toBe(false);
    expect(result.current.isSpeaking('user-1')).toBe(false);
  });

  it('force-enables the analysis clone when the source track is disabled (restart while muted)', () => {
    // Muted mic: published track is disabled when analysis starts
    mockMediaStreamTrack.enabled = false;
    mockMicPublication.isMuted = true;

    renderSpeaking();

    // clone() inherits enabled=false from the source; the hook must force it
    // back on so the analyser keeps reading real audio.
    expect(mockMediaStreamTrack.clone).toHaveBeenCalled();
    expect(mockAnalysisTrack.enabled).toBe(true);
    // The published track itself must stay disabled (mute wins)
    expect(mockMediaStreamTrack.enabled).toBe(false);
  });

  it('restarts analysis on trackUnmuted (fresh clone and analyser)', () => {
    renderSpeaking();
    expect(mockMediaStreamTrack.clone).toHaveBeenCalledTimes(1);

    mockMicPublication.isMuted = true;
    mockMediaStreamTrack.enabled = false;
    act(() => {
      participantHandlers.get('trackMuted')?.forEach(h => h(mockMicPublication));
    });

    mockMicPublication.isMuted = false;
    mockMediaStreamTrack.enabled = true;
    act(() => {
      participantHandlers.get('trackUnmuted')?.forEach(h => h(mockMicPublication));
    });

    // Old session torn down, fresh clone created for the new analyser
    expect(mockAnalysisTrack.stop).toHaveBeenCalled();
    expect(mockAudioContextClose).toHaveBeenCalled();
    expect(mockMediaStreamTrack.clone).toHaveBeenCalledTimes(2);
  });

  it('recovers speaking after analysis restarts while muted (device switch) and user unmutes', () => {
    const { result } = renderSpeaking();

    // Mute
    mockMicPublication.isMuted = true;
    mockMediaStreamTrack.enabled = false;
    act(() => {
      participantHandlers.get('trackMuted')?.forEach(h => h(mockMicPublication));
    });

    // Device switch while muted restarts analysis; the new clone would
    // inherit enabled=false without the fix
    act(() => {
      roomHandlers.get('activeDeviceChanged')?.forEach(h => h('audioinput'));
    });
    act(() => vi.advanceTimersByTime(250));
    expect(mockAnalysisTrack.enabled).toBe(true);

    // Unmute: LiveKit re-enables the track and fires trackUnmuted
    mockMicPublication.isMuted = false;
    mockMediaStreamTrack.enabled = true;
    act(() => {
      participantHandlers.get('trackUnmuted')?.forEach(h => h(mockMicPublication));
    });

    // Loud audio: indicator and gate must both recover
    audioLevel = 50;
    act(() => tickRAF(1));
    expect(result.current.isSpeaking('user-1')).toBe(true);
    expect(mockMediaStreamTrack.enabled).toBe(true);
  });

  it('ignores trackMuted/trackUnmuted for non-microphone publications', () => {
    const { result } = renderSpeaking();

    audioLevel = 50;
    act(() => tickRAF(1));
    expect(result.current.isSpeaking('user-1')).toBe(true);

    const cameraPub = { source: 'camera', isMuted: true };
    act(() => {
      participantHandlers.get('trackMuted')?.forEach(h => h(cameraPub));
    });

    // Mic gate state untouched — still speaking
    expect(result.current.isSpeaking('user-1')).toBe(true);
    act(() => tickRAF(1));
    expect(mockMediaStreamTrack.enabled).toBe(true);
  });

  it('deregisters trackMuted/trackUnmuted listeners on unmount', () => {
    const { unmount } = renderSpeaking();
    unmount();

    expect(mockLocalParticipant.off).toHaveBeenCalledWith('trackMuted', expect.any(Function));
    expect(mockLocalParticipant.off).toHaveBeenCalledWith('trackUnmuted', expect.any(Function));
  });

  // ------------------------------------------------------------------
  // Lifecycle: cleanup, track changes
  // ------------------------------------------------------------------

  it('re-enables track on cleanup (unmount)', () => {
    const { unmount } = renderSpeaking();

    // Close the gate
    audioLevel = 0;
    act(() => tickRAF(1));
    act(() => {
      vi.advanceTimersByTime(350);
      tickRAF(1);
    });
    expect(mockMediaStreamTrack.enabled).toBe(false);

    unmount();
    expect(mockMediaStreamTrack.enabled).toBe(true);
  });

  it('re-initializes on localTrackPublished', () => {
    renderSpeaking();

    act(() => {
      participantHandlers.get('localTrackPublished')?.forEach(h => h());
    });

    act(() => vi.advanceTimersByTime(250));

    expect(mockMediaStreamTrack.enabled).toBe(true);
  });

  it('stops analysis when the mic is unpublished', () => {
    renderSpeaking();

    act(() => {
      participantHandlers.get('localTrackUnpublished')?.forEach(h => h({ source: 'microphone' }));
    });

    expect(mockAudioContextClose).toHaveBeenCalled();
  });

  it.each(['screen_share', 'unknown'])('keeps gating the mic when another track (%s) is unpublished', (source) => {
    renderSpeaking();

    act(() => {
      participantHandlers.get('localTrackUnpublished')?.forEach(h => h({ source }));
    });

    expect(mockAudioContextClose).not.toHaveBeenCalled();
    audioLevel = 0;
    act(() => { tickRAF(); vi.advanceTimersByTime(350); tickRAF(); });
    expect(mockMediaStreamTrack.enabled).toBe(false);
  });

  it('cleans up event listeners on unmount', () => {
    const { unmount } = renderSpeaking();
    unmount();

    expect(mockLocalParticipant.off).toHaveBeenCalledWith('localTrackPublished', expect.any(Function));
    expect(mockLocalParticipant.off).toHaveBeenCalledWith('localTrackUnpublished', expect.any(Function));
  });

  // ------------------------------------------------------------------
  // Track cloning for analysis (gate lockout fix)
  // ------------------------------------------------------------------

  it('uses a cloned track for analysis, gating the original', () => {
    renderSpeaking();

    // clone() should have been called to create the analysis track
    expect(mockMediaStreamTrack.clone).toHaveBeenCalled();

    // Close the gate — original track should be disabled, clone stays enabled
    audioLevel = 0;
    act(() => tickRAF(1));
    act(() => {
      vi.advanceTimersByTime(350);
      tickRAF(1);
    });

    expect(mockMediaStreamTrack.enabled).toBe(false);
    expect(mockAnalysisTrack.enabled).toBe(true);
  });

  it('reopens gate when audio rises above threshold after being closed', () => {
    const { result } = renderSpeaking();

    // Close the gate
    audioLevel = 0;
    act(() => tickRAF(1));
    act(() => {
      vi.advanceTimersByTime(350);
      tickRAF(1);
    });
    expect(mockMediaStreamTrack.enabled).toBe(false);
    expect(result.current.isSpeaking('user-1')).toBe(false);

    // Because analysis uses a cloned track, the analyser still reads real audio.
    // Raise audio above threshold and wait past min close time — gate should reopen.
    audioLevel = 50;
    act(() => {
      vi.advanceTimersByTime(150);
      tickRAF(1);
    });

    expect(mockMediaStreamTrack.enabled).toBe(true);
    expect(result.current.isSpeaking('user-1')).toBe(true);
  });

  it('stops the cloned analysis track on cleanup', () => {
    const { unmount } = renderSpeaking();

    // Verify clone was used
    expect(mockMediaStreamTrack.clone).toHaveBeenCalled();

    unmount();

    expect(mockAnalysisTrack.stop).toHaveBeenCalled();
  });

  it('stops cloned track when local track is republished', () => {
    renderSpeaking();

    expect(mockMediaStreamTrack.clone).toHaveBeenCalledTimes(1);

    // Simulate track republish
    act(() => {
      participantHandlers.get('localTrackPublished')?.forEach(h => h());
    });

    // Old clone should be stopped
    expect(mockAnalysisTrack.stop).toHaveBeenCalled();

    // After delay, a new clone should be created
    act(() => vi.advanceTimersByTime(250));
    expect(mockMediaStreamTrack.clone).toHaveBeenCalledTimes(2);
  });

  it('falls back to original track if clone() fails', () => {
    mockMediaStreamTrack.clone.mockImplementation(() => { throw new Error('clone failed'); });

    renderSpeaking();

    // Should still work — gate controls the original track directly
    audioLevel = 50;
    act(() => tickRAF(1));
    expect(mockMediaStreamTrack.enabled).toBe(true);

    audioLevel = 0;
    act(() => tickRAF(1));
    act(() => {
      vi.advanceTimersByTime(350);
      tickRAF(1);
    });
    expect(mockMediaStreamTrack.enabled).toBe(false);
  });

  // ------------------------------------------------------------------
  // Device change handling
  // ------------------------------------------------------------------

  it('restarts analysis when active audio device changes', () => {
    renderSpeaking();

    expect(mockMediaStreamTrack.clone).toHaveBeenCalledTimes(1);

    // Simulate device change
    act(() => {
      roomHandlers.get('activeDeviceChanged')?.forEach(h => h('audioinput'));
    });

    // Old clone should be stopped
    expect(mockAnalysisTrack.stop).toHaveBeenCalled();
    expect(mockAudioContextClose).toHaveBeenCalled();

    // After delay, analysis restarts with new clone
    act(() => vi.advanceTimersByTime(250));
    expect(mockMediaStreamTrack.clone).toHaveBeenCalledTimes(2);
  });

  // The app binds the mic to the 'default' device right after publishing it, which stops the published track and
  // opens a new one, with no event when the device id stays 'default'. The gate may have started on the old one.
  it('listens to the new track when the published track is swapped, instead of disabling it for good (#1014)', () => {
    // The track being replaced has ended: its clone reads silence.
    const endedClone = { enabled: true, stop: vi.fn() };
    const endedTrack = { enabled: true, clone: vi.fn(() => endedClone) };
    const micPub = { source: 'microphone', isMuted: false, track: { mediaStreamTrack: endedTrack } };
    mockLocalParticipant.getTrackPublication.mockReturnValue(micPub);
    audioLevel = 0;
    const { unmount } = renderSpeaking();
    act(() => { vi.advanceTimersByTime(100); tickRAF(); });

    // The new track is live before the hold-open runs out; the user is talking.
    micPub.track.mediaStreamTrack = mockMediaStreamTrack as unknown as typeof endedTrack;
    act(() => { vi.advanceTimersByTime(250); tickRAF(); });

    expect(mockMediaStreamTrack.enabled).toBe(true);
    expect(mockMediaStreamTrack.clone).toHaveBeenCalledTimes(1);
    expect(endedClone.stop).toHaveBeenCalledTimes(1);

    audioLevel = 50;
    act(() => { vi.advanceTimersByTime(400); tickRAF(2); });
    expect(mockMediaStreamTrack.enabled).toBe(true);

    // And the gate works on the new track: one loop, closing on silence and opening again on speech.
    expect(rafCallbacks).toHaveLength(1);
    audioLevel = 0;
    act(() => { tickRAF(); vi.advanceTimersByTime(350); tickRAF(); });
    expect(mockMediaStreamTrack.enabled).toBe(false);
    audioLevel = 50;
    act(() => { vi.advanceTimersByTime(150); tickRAF(); });
    expect(mockMediaStreamTrack.enabled).toBe(true);
    unmount();
  });

  it('leaves a track swapped in while muted alone until the user unmutes', () => {
    const { unmount } = renderSpeaking();
    mockMicPublication.isMuted = true;
    const swapped = { enabled: false, clone: vi.fn(cloneImpl) };
    mockLocalParticipant.getTrackPublication.mockReturnValue({
      ...mockMicPublication,
      track: { mediaStreamTrack: swapped },
    });
    audioLevel = 50;
    act(() => { vi.advanceTimersByTime(500); tickRAF(2); });
    expect(swapped.enabled).toBe(false);
    expect(swapped.clone).not.toHaveBeenCalled();
    unmount();
  });

  it('does not restart analysis for non-audio device changes', () => {
    renderSpeaking();

    const cloneCountBefore = mockMediaStreamTrack.clone.mock.calls.length;

    act(() => {
      roomHandlers.get('activeDeviceChanged')?.forEach(h => h('videoinput'));
    });

    act(() => vi.advanceTimersByTime(250));

    // No additional clone calls — analysis was not restarted
    expect(mockMediaStreamTrack.clone).toHaveBeenCalledTimes(cloneCountBefore);
  });
});
