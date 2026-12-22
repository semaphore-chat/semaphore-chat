import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { Track } from 'livekit-client';
import {
  PLAY_PUBLISH_WAIT_MS,
  soundboardPlayer,
  SOUNDBOARD_TRACK_NAME,
  SUBSCRIBE_WAIT_MS,
} from '../../features/voice/soundboardPlayer';

// --- Mock WebAudio (jsdom has no AudioContext) ---
const decodedBuffer = { duration: 1 } as unknown as AudioBuffer;

function createMockSource() {
  return {
    buffer: null,
    connect: vi.fn(),
    start: vi.fn(),
    stop: vi.fn(),
    onended: null as null | (() => void),
  };
}

let lastSource: ReturnType<typeof createMockSource>;
let destinations = 0;
let lastGain: { gain: { value: number }; connect: ReturnType<typeof vi.fn> };
const closeSpy = vi.fn();
const resumeSpy = vi.fn().mockResolvedValue(undefined);
const decodeSpy = vi.fn().mockResolvedValue(decodedBuffer);

class MockAudioContext {
  state = 'running';
  destination = { name: 'ctx-destination' };
  createMediaStreamDestination() {
    const track = { id: `sb-track-${++destinations}`, readyState: 'live' };
    return { stream: { getAudioTracks: () => [track] } };
  }
  createGain() {
    lastGain = { gain: { value: 1 }, connect: vi.fn() };
    return lastGain;
  }
  createBufferSource() {
    lastSource = createMockSource();
    return lastSource;
  }
  decodeAudioData(buf: ArrayBuffer) {
    return decodeSpy(buf);
  }
  resume() {
    return resumeSpy();
  }
  close() {
    this.state = 'closed';
    return closeSpy();
  }
}

// --- Mock LiveKit Room / localParticipant ---
function createMockRoom() {
  const publications = new Map<string, unknown>();
  const publishTrack = vi.fn().mockImplementation((_track, opts) => {
    const pub = {
      trackSid: 'pub-sid',
      trackName: opts.name,
      source: opts.source,
      track: { mediaStreamTrack: _track },
    };
    publications.set(pub.trackSid, pub);
    return Promise.resolve(pub);
  });
  const unpublishTrack = vi.fn().mockResolvedValue(undefined);
  return {
    state: 'connected',
    localParticipant: {
      trackPublications: publications,
      publishTrack,
      unpublishTrack,
    },
  };
}

describe('soundboardPlayer', () => {
  beforeEach(() => {
    vi.stubGlobal('AudioContext', MockAudioContext);
    decodeSpy.mockClear();
    resumeSpy.mockClear();
    closeSpy.mockClear();
  });

  afterEach(async () => {
    await soundboardPlayer.dispose(null);
    vi.unstubAllGlobals();
  });

  it('publishes a track named "soundboard" with Source.Unknown on first play', async () => {
    const room = createMockRoom();
    const buf = new ArrayBuffer(8);

    await soundboardPlayer.play(room as never, 'file-1', buf);

    expect(room.localParticipant.publishTrack).toHaveBeenCalledTimes(1);
    const [, opts] = room.localParticipant.publishTrack.mock.calls[0];
    expect(opts.name).toBe(SOUNDBOARD_TRACK_NAME);
    expect(opts.source).toBe(Track.Source.Unknown);
    expect(lastSource.start).toHaveBeenCalled();
    // Connects to both the remote destination and the local monitor
    expect(lastSource.connect).toHaveBeenCalledTimes(2);
    expect(lastGain.connect).toHaveBeenCalled();
  });

  it('drops the clip while the Room is not connected', async () => {
    const room = createMockRoom();
    room.state = 'reconnecting';

    await soundboardPlayer.play(room as never, 'file-1', new ArrayBuffer(8));

    expect(room.localParticipant.publishTrack).not.toHaveBeenCalled();
    expect(decodeSpy).not.toHaveBeenCalled();
  });

  it('reuses the published track and caches the decoded buffer on repeat plays', async () => {
    const room = createMockRoom();
    const buf = new ArrayBuffer(8);

    await soundboardPlayer.play(room as never, 'file-1', buf);
    const firstSource = lastSource;
    await soundboardPlayer.play(room as never, 'file-1', buf);

    // Only published once for the session
    expect(room.localParticipant.publishTrack).toHaveBeenCalledTimes(1);
    // Decoded once (cached by fileId)
    expect(decodeSpy).toHaveBeenCalledTimes(1);
    // Previous source was stopped (stop-and-restart)
    expect(firstSource.stop).toHaveBeenCalled();
  });

  it('unpublishes the track and closes the context on dispose', async () => {
    const room = createMockRoom();
    await soundboardPlayer.play(room as never, 'file-1', new ArrayBuffer(8));

    await soundboardPlayer.dispose(room as never);

    expect(room.localParticipant.unpublishTrack).toHaveBeenCalledTimes(1);
    expect(closeSpy).toHaveBeenCalled();
  });

  it('does nothing harmful when disposed without ever playing', async () => {
    await expect(soundboardPlayer.dispose(null)).resolves.toBeUndefined();
  });

  it('waits SUBSCRIBE_WAIT_MS after publishing before starting the first clip (#1309)', async () => {
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
    try {
      const room = createMockRoom();
      lastSource = createMockSource();
      const stale = lastSource;
      const play = soundboardPlayer.play(room as never, 'file-1', new ArrayBuffer(8));
      await vi.advanceTimersByTimeAsync(SUBSCRIBE_WAIT_MS - 1);
      expect(room.localParticipant.publishTrack).toHaveBeenCalledTimes(1);
      expect(lastSource).toBe(stale);
      await vi.advanceTimersByTimeAsync(1);
      await play;
      expect(lastSource.start).toHaveBeenCalled();
    } finally {
      vi.useRealTimers();
    }
  });

  it('a stop() while the clip waits for its publish means it never starts', async () => {
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
    try {
      const room = createMockRoom();
      lastSource = createMockSource();
      const play = soundboardPlayer.play(room as never, 'file-1', new ArrayBuffer(8));
      await vi.advanceTimersByTimeAsync(10);
      soundboardPlayer.stop();
      await vi.advanceTimersByTimeAsync(SUBSCRIBE_WAIT_MS);
      await play;
      expect(lastSource.start).not.toHaveBeenCalled();
    } finally {
      vi.useRealTimers();
    }
  });

  it('gives the local monitor the gain asked for, and resolves ended on stop()', async () => {
    const room = createMockRoom();
    const { ended } = await soundboardPlayer.play(room as never, 'file-1', new ArrayBuffer(8), {
      monitorGain: 0.25,
    });
    expect(lastGain.gain.value).toBe(0.25);
    soundboardPlayer.stop();
    expect(lastSource.stop).toHaveBeenCalled();
    await ended;
  });

  it('two overlapping plays publish the track once (#803)', async () => {
    const room = createMockRoom();
    let release: () => void = () => undefined;
    const original = room.localParticipant.publishTrack.getMockImplementation()!;
    room.localParticipant.publishTrack.mockImplementationOnce(
      (track: unknown, opts: unknown) =>
        new Promise((resolve) => {
          release = () => resolve(original(track, opts));
        }),
    );

    const first = soundboardPlayer.play(room as never, 'warm', new ArrayBuffer(1));
    const second = soundboardPlayer.play(room as never, 'warm', new ArrayBuffer(1));
    await Promise.resolve();
    release();
    await Promise.all([first, second]);

    expect(room.localParticipant.publishTrack).toHaveBeenCalledTimes(1);
  });

  it('two presses racing the publish publish once', async () => {
    const room = createMockRoom();
    let release: () => void = () => undefined;
    const original = room.localParticipant.publishTrack.getMockImplementation()!;
    room.localParticipant.publishTrack.mockImplementationOnce(
      (track: unknown, opts: unknown) =>
        new Promise((resolve) => {
          release = () => resolve(original(track, opts));
        }),
    );

    const warm = soundboardPlayer.play(room as never, 'warm', new ArrayBuffer(1));
    const play = soundboardPlayer.play(room as never, 'file-1', new ArrayBuffer(8));
    for (let i = 0; i < 5; i += 1) await Promise.resolve();
    release();
    await Promise.all([warm, play]);

    expect(room.localParticipant.publishTrack).toHaveBeenCalledTimes(1);
    expect(lastSource.start).toHaveBeenCalled();
  });

  it('a refused publish leaves no publication, so the next play publishes again', async () => {
    const room = createMockRoom();
    room.localParticipant.publishTrack.mockRejectedValueOnce(
      new Error('no permission to publish mediaTrack source UNKNOWN'),
    );

    await expect(soundboardPlayer.play(room as never, 'warm', new ArrayBuffer(1))).rejects.toThrow();
    await soundboardPlayer.play(room as never, 'warm', new ArrayBuffer(1));

    expect(room.localParticipant.publishTrack).toHaveBeenCalledTimes(2);
    expect(room.localParticipant.trackPublications.size).toBe(1);
  });

  it('reuses a soundboard publication republished under a new sid (full reconnect)', async () => {
    const room = createMockRoom();
    await soundboardPlayer.play(room as never, 'warm', new ArrayBuffer(1));
    // LiveKit's republish publishes the same MediaStreamTrack again: a new publication object, a new sid.
    const publications = room.localParticipant.trackPublications as Map<string, object>;
    const [publication] = publications.values();
    publications.clear();
    publications.set('pub-sid-after-reconnect', { ...publication, trackSid: 'pub-sid-after-reconnect' });

    await soundboardPlayer.play(room as never, 'warm', new ArrayBuffer(1));
    await soundboardPlayer.play(room as never, 'file-1', new ArrayBuffer(8));

    expect(room.localParticipant.publishTrack).toHaveBeenCalledTimes(1);
  });

  it('a publish that finishes after dispose is unpublished, not kept', async () => {
    const room = createMockRoom();
    let release: () => void = () => undefined;
    const original = room.localParticipant.publishTrack.getMockImplementation()!;
    room.localParticipant.publishTrack.mockImplementationOnce(
      (track: unknown, opts: unknown) =>
        new Promise((resolve) => {
          release = () => resolve(original(track, opts));
        }),
    );

    const warm = soundboardPlayer.play(room as never, 'warm', new ArrayBuffer(1));
    await Promise.resolve();
    await soundboardPlayer.dispose(room as never);
    release();
    await warm;

    expect(room.localParticipant.unpublishTrack).toHaveBeenCalledTimes(1);
    // A new session starts clean: the next warm-up publishes rather than reusing the dead publication.
    room.localParticipant.trackPublications.clear();
    await soundboardPlayer.play(room as never, 'warm', new ArrayBuffer(1));
    expect(room.localParticipant.publishTrack).toHaveBeenCalledTimes(2);
  });

  it('a caller that joined a publish which then fails publishes again (refused mid-flight, the grant back since)', async () => {
    const room = createMockRoom();
    let refuse: (error: Error) => void = () => undefined;
    room.localParticipant.publishTrack.mockImplementationOnce(
      () =>
        new Promise((_resolve, reject) => {
          refuse = reject;
        }),
    );

    const first = soundboardPlayer.play(room as never, 'warm', new ArrayBuffer(1)); // the warm-up a moderator mute refuses mid-flight
    await Promise.resolve();
    const second = soundboardPlayer.play(room as never, 'warm', new ArrayBuffer(1)); // the warm-up after the mute is lifted
    await Promise.resolve();
    refuse(new Error('publication of local track timed out, no response from server'));
    await Promise.allSettled([first, second]);

    expect(room.localParticipant.publishTrack).toHaveBeenCalledTimes(2);
    expect(room.localParticipant.trackPublications.size).toBe(1);
  });

  it('republishes on a new destination track when LiveKit stopped the old one (unpublished by a server mute)', async () => {
    const room = createMockRoom();
    await soundboardPlayer.play(room as never, 'warm', new ArrayBuffer(1));
    const first = room.localParticipant.publishTrack.mock.calls[0][0] as { readyState: string };
    // LiveKit's handleLocalTrackUnpublished → unpublishTrack(track) stops it (stopLocalTrackOnUnpublish).
    first.readyState = 'ended';
    room.localParticipant.trackPublications.clear();

    await soundboardPlayer.play(room as never, 'warm', new ArrayBuffer(1));

    expect(room.localParticipant.publishTrack).toHaveBeenCalledTimes(2);
    const second = room.localParticipant.publishTrack.mock.calls[1][0] as { readyState: string };
    expect(second).not.toBe(first);
    expect(second.readyState).toBe('live');
    // A clip now goes into the live track's destination.
    await soundboardPlayer.play(room as never, 'file-1', new ArrayBuffer(8));
    expect(lastSource.connect.mock.calls[0][0].stream.getAudioTracks()[0]).toBe(second);
  });

  it('play() drops the clip, unplayed, when the track is not published within PLAY_PUBLISH_WAIT_MS', async () => {
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
    try {
      const room = createMockRoom();
      // A publish the server refused mid-flight: LiveKit has not given up on it yet.
      room.localParticipant.publishTrack.mockImplementationOnce(() => new Promise(() => undefined));
      soundboardPlayer.play(room as never, 'warm', new ArrayBuffer(1)).catch(() => undefined);
      let settled: 'played' | Error | null = null;
      const play = soundboardPlayer.play(room as never, 'file-1', new ArrayBuffer(8)).then(
        () => (settled = 'played'),
        (error: Error) => (settled = error),
      );
      for (let i = 0; i < 5; i += 1) await Promise.resolve();
      await vi.advanceTimersByTimeAsync(PLAY_PUBLISH_WAIT_MS - 1);
      expect(settled).toBeNull();
      await vi.advanceTimersByTimeAsync(1);
      await play;
      expect(settled).toBeInstanceOf(Error);
      expect(decodeSpy).not.toHaveBeenCalled();
    } finally {
      vi.useRealTimers();
    }
  });

  it('a running publish for another room is not shared', async () => {
    const roomA = createMockRoom();
    const roomB = createMockRoom();
    let release: () => void = () => undefined;
    const original = roomA.localParticipant.publishTrack.getMockImplementation()!;
    roomA.localParticipant.publishTrack.mockImplementationOnce(
      (track: unknown, opts: unknown) =>
        new Promise((resolve) => {
          release = () => resolve(original(track, opts));
        }),
    );

    const warmA = soundboardPlayer.play(roomA as never, 'warm', new ArrayBuffer(1));
    await soundboardPlayer.play(roomB as never, 'warm', new ArrayBuffer(1));
    release();
    await warmA;

    expect(roomB.localParticipant.publishTrack).toHaveBeenCalledTimes(1);
  });
});
