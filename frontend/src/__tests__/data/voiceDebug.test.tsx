/**
 * The Lounge's voice debug data: the plain snapshot's shape (room, your mic, each remote's subscription and
 * inbound audio, the log), that nothing polls while the sheet is closed, Export's downloaded JSON, and the
 * force-resubscribe toggling the SDK's subscribed flag false→true.
 */
import { afterEach, beforeEach, describe, expect, it, vi, type MockInstance } from 'vitest';
import { act, renderHook } from '@testing-library/react';
import type { Room } from 'livekit-client';
import type { VoiceEventEntry } from '../../hooks/useVoiceEventLogDef';
import type { DiagnosticsSnapshot } from '../../features/voice/voiceDiagnostics';

const m = vi.hoisted(() => ({
  room: null as unknown,
  events: [] as VoiceEventEntry[],
  clear: vi.fn(),
  speaking: new Map<string, boolean>(),
  captureDiagnostics: vi.fn(),
  actions: null as null | { forceResubscribeMic: (identity: string) => void },
}));

vi.mock('../../hooks/useVoiceConnection', () => ({
  useVoiceConnection: () => ({ state: { room: m.room }, actions: {} }),
}));
vi.mock('../../hooks/useSpeaking', () => ({
  useSpeaking: () => ({ speakingMap: m.speaking, isSpeaking: (id: string) => m.speaking.get(id) ?? false }),
}));
vi.mock('../../hooks/useVoiceEventLogDef', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../../hooks/useVoiceEventLogDef')>()),
  useVoiceEventLog: () => ({ events: m.events, clear: m.clear }),
}));
vi.mock('../../hooks/useTrackSubscription', () => ({
  useTrackSubscriptionActions: () => m.actions,
}));
vi.mock('../../features/voice/voiceDiagnostics', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../../features/voice/voiceDiagnostics')>()),
  captureDiagnostics: (...args: unknown[]) => m.captureDiagnostics(...args),
}));

import {
  EMPTY_VOICE_DEBUG,
  exportDiagnostics,
  readVoiceDebugSnapshot,
  useVoiceDebug,
  VOICE_DEBUG_POLL_MS,
} from '../../data/voiceDebug';

function statsReport(bytes: number): RTCStatsReport {
  return {
    forEach(callback: (stat: Record<string, unknown>) => void) {
      callback({
        type: 'inbound-rtp',
        kind: 'audio',
        bytesReceived: bytes,
        packetsReceived: 120,
        packetsLost: 3,
        jitter: 0.012,
        audioLevel: 0.2,
        totalAudioEnergy: 42.5,
      });
      callback({ type: 'candidate-pair', nominated: true, currentRoundTripTime: 0.068 });
    },
  } as unknown as RTCStatsReport;
}

interface FakeMicTrack {
  attachedElements: unknown[];
  getVolume(): number;
  getRTCStatsReport(): Promise<RTCStatsReport>;
}

interface FakeMic {
  source: string;
  subscriptionStatus: string;
  isSubscribed: boolean;
  isMuted: boolean;
  setSubscribed: ReturnType<typeof vi.fn>;
  track: FakeMicTrack;
}

interface FakeRemote {
  identity: string;
  name?: string;
  connectionQuality: string;
  trackPublications: Map<string, FakeMic>;
}

function fakeRemote(options: {
  identity: string;
  bytes: number;
  muted?: boolean;
  subscribed?: boolean;
}): FakeRemote {
  return {
    identity: options.identity,
    name: options.identity.toUpperCase(),
    connectionQuality: 'good',
    trackPublications: new Map([
      [
        'mic',
        {
          source: 'microphone',
          subscriptionStatus: options.subscribed === false ? 'unsubscribed' : 'subscribed',
          isSubscribed: options.subscribed !== false,
          isMuted: options.muted ?? false,
          setSubscribed: vi.fn(),
          track: {
            attachedElements: [{}],
            getVolume: () => 0.8,
            getRTCStatsReport: async () => statsReport(options.bytes),
          },
        } satisfies FakeMic,
      ],
    ]),
  };
}

interface FakeRoom {
  state: string;
  numParticipants: number;
  localParticipant: {
    trackPublications: Map<string, unknown>;
    isSpeaking: boolean;
    connectionQuality: string;
  };
  remoteParticipants: Map<string, FakeRemote>;
}

function fakeRoom(remotes: FakeRemote[] = [fakeRemote({ identity: 'u-b', bytes: 1_000 })]): FakeRoom {
  return {
    state: 'connected',
    numParticipants: remotes.length + 1,
    localParticipant: {
      trackPublications: new Map([
        ['mic', { source: 'microphone', isMuted: false, track: { mediaStreamTrack: null } }],
      ]),
      isSpeaking: false,
      connectionQuality: 'excellent',
    },
    remoteParticipants: new Map(remotes.map((remote) => [remote.identity, remote])),
  };
}

beforeEach(() => {
  vi.clearAllMocks();
  m.events = [];
  m.speaking = new Map();
  m.room = null;
  m.actions = null;
});

describe('readVoiceDebugSnapshot', () => {
  it('reads the room, your mic and each remote microphone as plain data', async () => {
    const room = fakeRoom();
    const previous = new Map<string, { bytes: number; ts: number }>();

    const first = await readVoiceDebugSnapshot({
      room: room as unknown as Room,
      events: [],
      paused: false,
      speaking: new Map([['u-b', true]]),
      level: 37,
      previous,
      now: 1_000,
    });

    expect(first.room).toEqual({ state: 'connected', participants: 2, quality: 'excellent' });
    expect(first.mic).toEqual({ published: true, muted: false, hasTrack: true, speaking: false, level: 37 });
    expect(first.remotes).toHaveLength(1);
    expect(first.remotes[0]).toMatchObject({
      identity: 'u-b',
      name: 'U-B',
      quality: 'good',
      micPublished: true,
      subscription: 'subscribed',
      hasTrack: true,
      muted: false,
      speaking: true,
      attachedElements: 1,
      volume: 0.8,
      bitrateKbps: null,
      audioLevel: 0.2,
      energy: 42.5,
      packetsReceived: 120,
      packetsLost: 3,
      jitterMs: 12,
      rttMs: 68,
      health: { severity: 'ok', label: 'Healthy' },
    });

    // A second read one second later with more bytes derives the inbound bitrate.
    const pub = room.remoteParticipants.get('u-b')!.trackPublications.get('mic')!;
    pub.track.getRTCStatsReport = async () => statsReport(2_000);
    const second = await readVoiceDebugSnapshot({
      room: room as unknown as Room,
      events: [],
      paused: false,
      speaking: new Map(),
      level: 0,
      previous,
      now: 2_000,
    });
    expect(second.remotes[0].bitrateKbps).toBeCloseTo(8, 5);
  });

  it('reports no room when there is none', async () => {
    const snapshot = await readVoiceDebugSnapshot({
      room: null,
      events: [],
      paused: false,
      speaking: new Map(),
      level: 0,
      previous: new Map(),
    });
    expect(snapshot.room).toBeNull();
    expect(snapshot.remotes).toEqual([]);
  });

  it('flags a remote whose mic is not subscribed', async () => {
    const room = fakeRoom([fakeRemote({ identity: 'u-b', bytes: 0, subscribed: false })]);
    const snapshot = await readVoiceDebugSnapshot({
      room: room as unknown as Room,
      events: [],
      paused: false,
      speaking: new Map(),
      level: 0,
      previous: new Map(),
    });
    expect(snapshot.remotes[0].subscription).toBe('unsubscribed');
    expect(snapshot.remotes[0].health.severity).toBe('error');
  });
});

describe('useVoiceDebug', () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it('does not poll while the sheet is closed', async () => {
    const remote = fakeRemote({ identity: 'u-b', bytes: 1_000 });
    const stats = vi.spyOn(remote.trackPublications.get('mic')!.track, 'getRTCStatsReport');
    m.room = fakeRoom([remote]);

    const { rerender } = renderHook(({ open }: { open: boolean }) => useVoiceDebug(open), {
      initialProps: { open: false },
    });
    await act(async () => {
      await vi.advanceTimersByTimeAsync(VOICE_DEBUG_POLL_MS * 3);
    });
    expect(stats).not.toHaveBeenCalled();

    rerender({ open: true });
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
    expect(stats).toHaveBeenCalledTimes(1);
  });

  it('returns a refreshed snapshot while open, with the paused event log frozen', async () => {
    m.room = fakeRoom();
    m.events = [{ id: 1, timestamp: 1, severity: 'info', category: 'connection', message: 'Room connected' }];

    const { result } = renderHook(() => useVoiceDebug(true));
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
    expect(result.current.snapshot.room?.state).toBe('connected');
    expect(result.current.snapshot.events).toHaveLength(1);
    expect(result.current.snapshot.paused).toBe(false);

    act(() => result.current.togglePause());
    expect(result.current.snapshot.paused).toBe(true);
    m.events = [
      ...m.events,
      { id: 2, timestamp: 2, severity: 'info', category: 'participant', message: 'u-b joined' },
    ];
    await act(async () => {
      await vi.advanceTimersByTimeAsync(VOICE_DEBUG_POLL_MS);
    });
    expect(result.current.snapshot.events).toHaveLength(1);

    act(() => result.current.togglePause());
    expect(result.current.snapshot.paused).toBe(false);
    expect(result.current.snapshot.events).toHaveLength(2);

    act(() => result.current.clearLog());
    expect(m.clear).toHaveBeenCalled();
    expect(result.current.snapshot.events).toEqual([]);
  });

  it('stops polling when the sheet closes and after unmount', async () => {
    const remote = fakeRemote({ identity: 'u-b', bytes: 1_000 });
    const stats = vi.spyOn(remote.trackPublications.get('mic')!.track, 'getRTCStatsReport');
    m.room = fakeRoom([remote]);

    const { rerender, unmount } = renderHook(({ open }: { open: boolean }) => useVoiceDebug(open), {
      initialProps: { open: true },
    });
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
    expect(stats).toHaveBeenCalledTimes(1);

    rerender({ open: false });
    await act(async () => {
      await vi.advanceTimersByTimeAsync(VOICE_DEBUG_POLL_MS * 3);
    });
    expect(stats).toHaveBeenCalledTimes(1);

    rerender({ open: true });
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
    expect(stats).toHaveBeenCalledTimes(2);

    unmount();
    await act(async () => {
      await vi.advanceTimersByTimeAsync(VOICE_DEBUG_POLL_MS * 3);
    });
    expect(stats).toHaveBeenCalledTimes(2);
  });

  it('starts fresh when reopened: no frozen log, no snapshot from the closed sheet', async () => {
    m.room = fakeRoom();
    m.events = [{ id: 1, timestamp: 1, severity: 'info', category: 'connection', message: 'Room connected' }];

    const { result, rerender } = renderHook(({ open }: { open: boolean }) => useVoiceDebug(open), {
      initialProps: { open: true },
    });
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
    act(() => result.current.togglePause());
    expect(result.current.snapshot.paused).toBe(true);

    rerender({ open: false });
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
    expect(result.current.snapshot).toEqual({ ...EMPTY_VOICE_DEBUG });

    m.events = [
      ...m.events,
      { id: 2, timestamp: 2, severity: 'info', category: 'participant', message: 'u-b joined' },
    ];
    rerender({ open: true });
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
    expect(result.current.snapshot.paused).toBe(false);
    expect(result.current.snapshot.events).toHaveLength(2);
  });

  it('exports the live log even while paused', async () => {
    const createObjectURL = vi.fn(() => 'blob:live');
    URL.createObjectURL = createObjectURL as unknown as typeof URL.createObjectURL;
    URL.revokeObjectURL = vi.fn();
    const click = vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(() => undefined);
    m.captureDiagnostics.mockResolvedValue({
      capturedAt: 1,
      remotes: [],
    } as unknown as DiagnosticsSnapshot);
    m.room = fakeRoom();
    m.events = [{ id: 1, timestamp: 1, severity: 'info', category: 'connection', message: 'Room connected' }];

    const { result, rerender } = renderHook(() => useVoiceDebug(true));
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
    act(() => result.current.togglePause());
    m.events = [
      ...m.events,
      { id: 2, timestamp: 2, severity: 'info', category: 'participant', message: 'u-b joined' },
    ];
    // The log's provider re-renders on an appended event; Export still takes that live buffer.
    rerender();

    await act(async () => {
      await result.current.exportDiagnostics();
    });

    const calls = m.captureDiagnostics.mock.calls;
    const [, exportedEvents] = calls[calls.length - 1] as [unknown, VoiceEventEntry[]];
    expect(exportedEvents.map((entry) => entry.id)).toEqual([1, 2]);
    // The view is still frozen at what Pause captured.
    expect(result.current.snapshot.events).toHaveLength(1);
    click.mockRestore();
  });

  it('does not start a second tick while the stats read is slow', async () => {
    const remote = fakeRemote({ identity: 'u-b', bytes: 1_000 });
    const pub = remote.trackPublications.get('mic')!;
    const stats = vi.fn(
      () =>
        new Promise<RTCStatsReport>((resolve) => {
          setTimeout(() => resolve(statsReport(2_000)), 2_500);
        }),
    );
    pub.track.getRTCStatsReport = stats;
    m.room = fakeRoom([remote]);

    renderHook(() => useVoiceDebug(true));
    await act(async () => {
      await vi.advanceTimersByTimeAsync(2_500);
    });
    expect(stats).toHaveBeenCalledTimes(1);
  });

  it('resubscribes through the shared TrackSubscription actions', async () => {
    const forceResubscribeMic = vi.fn();
    m.actions = { forceResubscribeMic };
    m.room = fakeRoom();

    const { result } = renderHook(() => useVoiceDebug(true));
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });

    expect(result.current.resubscribeMic('u-b')).toBe(true);
    expect(forceResubscribeMic).toHaveBeenCalledWith('u-b');
  });
});

describe('exportDiagnostics', () => {
  const createObjectURL = vi.fn<(blob: Blob) => string>(() => 'blob:voice-diagnostics');
  const revokeObjectURL = vi.fn();
  let click: MockInstance<HTMLAnchorElement['click']>;

  beforeEach(() => {
    URL.createObjectURL = createObjectURL as unknown as typeof URL.createObjectURL;
    URL.revokeObjectURL = revokeObjectURL as unknown as typeof URL.revokeObjectURL;
    click = vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(() => undefined);
  });
  afterEach(() => {
    click.mockRestore();
  });

  it('downloads the captureDiagnostics JSON with every remote identity', async () => {
    m.captureDiagnostics.mockResolvedValue({
      capturedAt: 1_700_000_000_000,
      remotes: [{ identity: 'u-b' }],
    } as unknown as DiagnosticsSnapshot);
    const events: VoiceEventEntry[] = [
      { id: 1, timestamp: 1, severity: 'info', category: 'connection', message: 'Room connected' },
    ];

    const snapshot = await exportDiagnostics(fakeRoom() as unknown as Room, events);

    expect(m.captureDiagnostics).toHaveBeenCalledWith(expect.anything(), events);
    expect(snapshot?.capturedAt).toBe(1_700_000_000_000);
    expect(click).toHaveBeenCalledTimes(1);
    expect(revokeObjectURL).toHaveBeenCalledWith('blob:voice-diagnostics');

    const blob = createObjectURL.mock.calls[0][0] as Blob;
    const json = await blob.text();
    expect(json).toContain('"identity": "u-b"');
    expect(click.mock.instances[0]).toBeInstanceOf(HTMLAnchorElement);
    expect((click.mock.instances[0] as HTMLAnchorElement).download).toBe(
      'voice-diagnostics-1700000000000.json',
    );
  });

  it('returns null when the capture fails', async () => {
    m.captureDiagnostics.mockRejectedValue(new Error('no room'));
    await expect(exportDiagnostics(null, [])).resolves.toBeNull();
    expect(click).not.toHaveBeenCalled();
  });
});
