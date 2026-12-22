/**
 * Pins patches/livekit-client@2.22.3.patch (see patches/README.md). These
 * tests drive livekit-client's real RTCEngine, so they fail without the patch.
 *
 * The bug: RTCEngine.waitForRestarted() resolved at once whenever pcState was
 * Connected. In a full reconnect the new peer connection reaches `connected`
 * within milliseconds of the join, while the engine is still inside
 * restartConnection(), which sleeps a fixed 2 s (minReconnectWait) before it
 * emits Restarted. So Room.handleSignalRestarted declared the room Reconnected
 * and flushed its event buffer while engine.pendingReconnect was still true,
 * and Room.emitWhenConnected put every RoomEvent of the next ~2 s
 * (TrackSubscriptionStatusChanged, TrackMuted, ...) into Room.bufferedEvents,
 * which nothing flushes again. Since livekit-client 2.18.1 (#1860) that
 * includes TrackSubscribed: after a full reconnect the app never saw it for
 * the mics it re-subscribes, AudioRenderer attached no <audio> element, and
 * the user heard nobody (the nightly voice E2E full-reconnect specs).
 *
 * The patch keeps waitForRestarted() waiting for the real Restarted event
 * while a reconnect attempt is in flight, the same "connected and not
 * attempting a reconnect" test RTCEngine already uses elsewhere.
 */
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { Room, Track } from 'livekit-client';
import { dropExtraMics } from '../../features/voice/voiceActions';

// RTCEngine's internal PCState enum (not exported): New = 0, Connected = 1.
const PC_STATE_CONNECTED = 1;

interface EngineInternals {
  pcState: number;
  attemptingReconnect: boolean;
  waitForRestarted: () => Promise<void>;
  emit: (event: string, ...args: unknown[]) => boolean;
}

function engineOf(room: Room): EngineInternals {
  return (room as unknown as { engine: EngineInternals }).engine;
}

/** Whether `promise` settles within one macrotask. */
async function settlesNow(promise: Promise<unknown>): Promise<boolean> {
  let settled = false;
  promise.then(
    () => (settled = true),
    () => (settled = true),
  );
  await new Promise((resolve) => setTimeout(resolve, 0));
  return settled;
}

describe('livekit-client patch: RTCEngine.waitForRestarted during a full reconnect', () => {
  it('waits for Restarted while a reconnect attempt is in flight, even though the PC already connected', async () => {
    const engine = engineOf(new Room());
    engine.pcState = PC_STATE_CONNECTED;
    engine.attemptingReconnect = true;

    const restarted = engine.waitForRestarted();
    expect(await settlesNow(restarted)).toBe(false);

    engine.emit('restarted');
    await expect(restarted).resolves.toBeUndefined();
  });

  it('still resolves at once when connected and no reconnect attempt is running', async () => {
    const engine = engineOf(new Room());
    engine.pcState = PC_STATE_CONNECTED;
    engine.attemptingReconnect = false;

    expect(await settlesNow(engine.waitForRestarted())).toBe(true);
  });
});

// SignalConnectionState (not exported): CONNECTING = 0, CONNECTED = 1.
const SIGNAL_CONNECTED = 1;

class FakeMediaStreamTrack extends EventTarget {
  readonly kind = 'audio';
  constructor(readonly id = 'cid-1') {
    super();
  }
  label = 'fake';
  enabled = true;
  muted = false;
  readyState = 'live';
  getSettings() {
    return {};
  }
  getConstraints() {
    return {};
  }
  stop() {
    this.readyState = 'ended';
  }
}

class FakeMediaStream {
  constructor(private readonly tracks: unknown[] = []) {}
  getTracks() {
    return this.tracks;
  }
  getAudioTracks() {
    return this.tracks;
  }
}

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (error: Error) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

const flush = () => new Promise((resolve) => setTimeout(resolve, 0));

const TRACK_INFO = { sid: 'TR_x', codecs: [], audioFeatures: [] };

/** The real LocalParticipant over a real RTCEngine whose network calls are held by the test. */
function publisher() {
  const room = new Room();
  const engine = (room as unknown as { engine: Record<string, unknown> }).engine;
  const participant = room.localParticipant;
  const added = deferred<typeof TRACK_INFO>();
  const negotiated = deferred<void>();
  const createSender = vi.fn().mockResolvedValue({});
  Object.assign(engine, {
    _isClosed: false,
    addTrack: vi.fn(() => added.promise),
    createSender,
    negotiate: vi.fn(() => negotiated.promise),
    removeTrack: vi.fn(() => false),
    pcManager: { currentState: 0, publisher: { getTransceivers: () => [], removeTrack: vi.fn() } },
  });
  Object.defineProperty(engine.client as object, 'currentState', { value: SIGNAL_CONNECTED });
  Object.assign(participant, { permissions: { canPublish: true, canPublishSources: [] } });
  // Our server sends a codec list, which is what made livekit-client send media before the answer.
  (participant as unknown as { setEnabledPublishCodecs: (c: { mime: string }[]) => void }).setEnabledPublishCodecs([
    { mime: 'video/VP8' },
  ]);
  const publish = () => participant.publishTrack(new FakeMediaStreamTrack() as unknown as MediaStreamTrack);
  return {
    room,
    engine,
    participant,
    publish,
    added,
    negotiated,
    createSender,
    unpublishedByServer: () =>
      (engine as unknown as EngineInternals).emit('localTrackUnpublished', { trackSid: 'TR_x' }),
    restarting: () => (engine as unknown as EngineInternals).emit('restarting'),
  };
}

describe('livekit-client patch: publishing a track', () => {
  beforeEach(() => {
    vi.stubGlobal('MediaStreamTrack', FakeMediaStreamTrack);
    vi.stubGlobal('MediaStream', FakeMediaStream);
  });
  afterEach(() => vi.unstubAllGlobals());

  it('sends no media until the server has accepted the track (#815)', async () => {
    const p = publisher();
    const published = p.publish();
    await flush();
    expect(p.createSender).not.toHaveBeenCalled();

    p.added.resolve(TRACK_INFO);
    p.negotiated.resolve();
    await published;
    expect(p.createSender).toHaveBeenCalledTimes(1);
  });

  it('sends no media at all for a refused track', async () => {
    const p = publisher();
    const failed = expect(p.publish()).rejects.toThrow('refused');
    await flush();
    p.added.reject(new Error('refused'));
    await failed;
    expect(p.createSender).not.toHaveBeenCalled();
  });

  it('drops a publication the server unpublished while it was still negotiating', async () => {
    const p = publisher();
    const failed = expect(p.publish()).rejects.toThrow('unpublished');
    p.added.resolve(TRACK_INFO);
    await flush();
    p.unpublishedByServer();
    p.negotiated.resolve();
    await failed;
    expect(p.participant.trackPublications.size).toBe(0);
  });

  it('forgets such an unpublish on a full reconnect', async () => {
    const p = publisher();
    p.unpublishedByServer();
    p.restarting();
    // Restarting makes publishTrack wait for the reconnect.
    Object.assign(p.participant, { reconnectFuture: undefined });
    p.added.resolve(TRACK_INFO);
    p.negotiated.resolve();
    await p.publish();
    expect(p.participant.trackPublications.size).toBe(1);
  });
});

/** Not the patch: the app's answer to two microphone publications, on the real library (voiceActions.ts). */
describe('two microphone publications', () => {
  beforeEach(() => {
    vi.stubGlobal('MediaStreamTrack', FakeMediaStreamTrack);
    vi.stubGlobal('MediaStream', FakeMediaStream);
  });
  afterEach(() => vi.unstubAllGlobals());

  /** A republished mic and the one an unmute opened meanwhile. */
  async function publishTwoMics() {
    const p = publisher();
    let sid = 0;
    // As the server answers: the source is TrackSource.MICROPHONE (2).
    Object.assign(p.engine, { addTrack: vi.fn(async () => ({ ...TRACK_INFO, sid: `TR_${++sid}`, source: 2 })) });
    p.negotiated.resolve();
    const publishMic = (id: string) =>
      p.participant.publishTrack(new FakeMediaStreamTrack(id) as unknown as MediaStreamTrack, {
        source: Track.Source.Microphone,
      });
    return { ...p, publishMic };
  }
  const state = (isServerMuted: boolean) => ({
    getVoiceState: () => ({ isServerMuted, isDeafened: false }) as never,
  });

  it('is what the library leaves alone, and its mute silences only the first', async () => {
    const p = await publishTwoMics();
    const first = await p.publishMic('a');
    const second = await p.publishMic('b');
    await p.participant.setMicrophoneEnabled(false);
    expect(p.participant.trackPublications.size).toBe(2);
    expect(first.isMuted).toBe(true);
    expect(second.isMuted).toBe(false);
  });

  it.each([
    ['live', false],
    ['muted', true],
  ])('leaves one publication, %s as the state asks', async (_name, muted) => {
    const p = await publishTwoMics();
    p.participant.on('localTrackPublished', () => dropExtraMics(p.room, state(muted)));
    const first = await p.publishMic('a');
    const second = await p.publishMic('b');
    await flush();
    expect([...p.participant.trackPublications.values()]).toEqual([first]);
    expect(first.isMuted).toBe(muted);
    expect(second.track).toBeUndefined();
  });
});

describe('livekit-client patch: a forced relay (#309)', () => {
  const policyFor = (rtcConfig: RTCConfiguration) => {
    const engine = (new Room() as unknown as {
      engine: { rtcConfig: RTCConfiguration; makeRTCConfiguration: (response: unknown) => RTCConfiguration };
    }).engine;
    engine.rtcConfig = rtcConfig;
    // ClientConfigSetting.ENABLED = 2
    return engine.makeRTCConfiguration({ clientConfiguration: { forceRelay: 2 }, iceServers: [] }).iceTransportPolicy;
  };

  it('is obeyed when the caller chose no policy', () => {
    expect(policyFor({})).toBe('relay');
  });

  it('gives way to a policy the caller set', () => {
    expect(policyFor({ iceTransportPolicy: 'all' })).toBe('all');
  });
});
