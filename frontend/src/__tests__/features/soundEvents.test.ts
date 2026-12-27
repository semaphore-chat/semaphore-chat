import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import {
  BADGE_MIN_MS,
  ENTRANCE_MAX_MS,
  ENTRANCE_WAIT_MS,
  LATE_AFTER_MS,
  MAX_SOUNDS,
  SoundEvents,
  type SoundOutput,
} from '../../features/voice/soundEvents';

const prefs = { volume: 100, muted: new Set<string>(), percent: new Map<string, number>(), entrances: true };

function createOutput() {
  const ended = new Map<string, () => void>();
  return {
    ended,
    load: vi.fn((fileId: string): Promise<string> => Promise.resolve(`clip:${fileId}`)),
    resume: vi.fn((): Promise<boolean> => Promise.resolve(true)),
    duration: vi.fn((_clip: string): number => 10),
    start: vi.fn((key: string, _clip: string, _gain: number, onEnded: () => void) => {
      ended.set(key, onEnded);
    }),
    setGain: vi.fn(),
    stop: vi.fn(),
  } satisfies SoundOutput<string> & { ended: Map<string, () => void> };
}

let plays = 0;
function sound(userId = 'bo', extra: Partial<Parameters<SoundEvents<string>['played']>[0]> = {}) {
  plays += 1;
  return {
    playId: `play-${plays}`,
    channelId: 'room',
    communityId: 'community',
    userId,
    soundId: 'sound',
    fileId: 'file',
    name: 'Airhorn',
    emoji: null,
    carrier: 'event' as const,
    ...extra,
  };
}

let output: ReturnType<typeof createOutput>;
let events: SoundEvents<string>;
const badges = () => [...events.getSnapshot().badges.keys()];

beforeEach(() => {
  vi.useFakeTimers();
  prefs.volume = 100;
  prefs.muted.clear();
  prefs.percent.clear();
  prefs.entrances = true;
  output = createOutput();
  events = new SoundEvents<string>(output, {
    volume: () => prefs.volume,
    muted: (userId) => prefs.muted.has(userId),
    userPercent: (userId) => prefs.percent.get(userId) ?? 100,
    entrances: () => prefs.entrances,
  });
  events.setCall('room', 'community', 'me');
});

afterEach(() => {
  events.stopAll();
  vi.useRealTimers();
});

describe('soundEvents', () => {
  it("plays your own from the POST's answer and ignores your own event, so it sounds once", async () => {
    const payload = sound('me');
    await events.received(payload);
    expect(output.start).not.toHaveBeenCalled();
    await events.played(payload, { own: true });
    await events.received(payload);
    expect(output.start).toHaveBeenCalledTimes(1);
    expect(events.getSnapshot().own).toEqual({ playId: payload.playId, soundId: 'sound', channelId: 'room' });
  });

  it('ignores a sound for a call you are not in', async () => {
    await events.received(sound('bo', { channelId: 'elsewhere' }));
    events.setCall(null, null, 'me');
    await events.received(sound('bo'));
    expect(output.load).not.toHaveBeenCalled();
    expect(badges()).toEqual([]);
  });

  it("never fetches or plays a `track` carrier's file; it shows who played", async () => {
    await events.received(sound('bo', { carrier: 'track' }));
    expect(badges()).toEqual(['bo']);
    expect(output.load).not.toHaveBeenCalled();
    expect(output.start).not.toHaveBeenCalled();
    vi.advanceTimersByTime(BADGE_MIN_MS);
    expect(badges()).toEqual([]);
  });

  it('shows the badge only, without a fetch, at volume 0 or for a muted person', async () => {
    prefs.muted.add('bo');
    await events.received(sound('bo'));
    prefs.volume = 0;
    await events.received(sound('cy'));
    expect(badges()).toEqual(['bo', 'cy']);
    expect(output.load).not.toHaveBeenCalled();
  });

  it("follows the person's voice volume, also while playing; your own does not", async () => {
    prefs.percent.set('bo', 50);
    prefs.percent.set('me', 20);
    const theirs = sound('bo');
    await events.received(theirs);
    await events.played(sound('me'), { own: true });
    expect(output.start.mock.calls.map((call) => call[2])).toEqual([0.5, 1]);
    prefs.muted.add('bo');
    events.refreshGains();
    expect(output.setGain).toHaveBeenCalledWith(theirs.playId, 0);
  });

  it('drops a sound that is not ready within 2 s, badge only', async () => {
    let finish: (clip: string) => void = () => undefined;
    output.load.mockReturnValueOnce(new Promise((resolve) => (finish = resolve)));
    const result = events.received(sound());
    await vi.advanceTimersByTimeAsync(LATE_AFTER_MS + 1);
    finish('clip');
    await expect(result).resolves.toBe('badge');
    expect(output.start).not.toHaveBeenCalled();
  });

  it('drops a sound while the browser blocks audio', async () => {
    output.resume.mockResolvedValueOnce(false);
    await expect(events.received(sound())).resolves.toBe('badge');
    expect(output.start).not.toHaveBeenCalled();
  });

  it('reports a file that fails to load and keeps the badge', async () => {
    output.load.mockRejectedValueOnce(new Error('404'));
    await expect(events.received(sound())).resolves.toBe('failed');
    expect(badges()).toEqual(['bo']);
  });

  it('stops only a play with that playId and that userId', async () => {
    const payload = sound('bo');
    await events.received(payload);
    events.stopped({ playId: payload.playId, userId: 'cy' });
    events.stopped({ playId: 'other', userId: 'bo' });
    expect(output.stop).not.toHaveBeenCalled();
    events.stopped({ playId: payload.playId, userId: 'bo' });
    expect(output.stop).toHaveBeenCalledWith(payload.playId);
    expect(badges()).toEqual([]);
  });

  it('a stop during the fetch cancels the start', async () => {
    let finish: (clip: string) => void = () => undefined;
    output.load.mockReturnValueOnce(new Promise((resolve) => (finish = resolve)));
    const payload = sound();
    const result = events.received(payload);
    events.stopped(payload);
    finish('clip');
    await result;
    expect(output.start).not.toHaveBeenCalled();
  });

  it('a new sound replaces that person, different people overlap, the ninth drops the oldest', async () => {
    const first = sound('a');
    await events.received(first);
    const second = sound('a');
    await events.received(second);
    expect(output.stop).toHaveBeenCalledWith(first.playId);
    for (let i = 1; i < MAX_SOUNDS; i += 1) await events.received(sound(`user-${i}`));
    expect(output.stop).toHaveBeenCalledTimes(1);
    await events.received(sound('ninth'));
    expect(output.stop).toHaveBeenLastCalledWith(second.playId);
    expect(badges()).toHaveLength(MAX_SOUNDS);
  });

  it('stops and refuses the server-muted', async () => {
    const payload = sound('bo');
    await events.received(payload);
    events.setBlocked(new Set(['bo']));
    expect(output.stop).toHaveBeenCalledWith(payload.playId);
    await events.received(sound('bo'));
    expect(output.start).toHaveBeenCalledTimes(1);
  });

  it('stops a timed out person only for this community', async () => {
    await events.received(sound('bo'));
    events.timedOut({ userId: 'bo', communityId: 'other' });
    expect(badges()).toEqual(['bo']);
    events.timedOut({ userId: 'bo', communityId: 'community' });
    expect(badges()).toEqual([]);
  });

  it('leaving or switching the call stops everything, the track too', async () => {
    const stop = vi.fn();
    await events.played(sound('me', { carrier: 'track' }), {
      own: true,
      track: { ended: new Promise(() => undefined), stop },
    });
    const theirs = sound('bo');
    await events.received(theirs);
    events.setCall('other-room', 'community', 'me');
    expect(stop).toHaveBeenCalledTimes(1);
    expect(output.stop).toHaveBeenCalledWith(theirs.playId);
    expect(badges()).toEqual([]);
  });

  it('keeps the badge at least 2 s, and until the sound ends', async () => {
    const short = sound('bo');
    await events.received(short);
    output.ended.get(short.playId)!();
    expect(badges()).toEqual(['bo']);
    const mine = sound('me');
    await events.played(mine, { own: true });
    output.ended.get(mine.playId)!();
    // Over: nothing left to stop, though its badge stays.
    expect(events.getSnapshot().own).toBeNull();
    events.stopUser('me');
    vi.advanceTimersByTime(BADGE_MIN_MS);
    expect(badges()).toEqual([]);
    const long = sound('cy');
    await events.received(long);
    vi.advanceTimersByTime(10_000);
    expect(badges()).toEqual(['cy']);
    output.ended.get(long.playId)!();
    expect(badges()).toEqual([]);
  });

  it('cools down for as long as the server says', () => {
    events.setCooldown(700);
    expect(events.getSnapshot().coolingDown).toBe(true);
    vi.advanceTimersByTime(700);
    expect(events.getSnapshot().coolingDown).toBe(false);
  });

  it('keeps your own unheard sound stoppable: 30 s at volume 0, its length when it arrives late', async () => {
    prefs.volume = 0;
    await events.played(sound('me'), { own: true });
    vi.advanceTimersByTime(29_999);
    expect(events.getSnapshot().own).not.toBeNull();
    vi.advanceTimersByTime(1);
    expect(events.getSnapshot().own).toBeNull();
    expect(badges()).toEqual([]);

    prefs.volume = 100;
    let finish: (clip: string) => void = () => undefined;
    output.load.mockReturnValueOnce(new Promise((resolve) => (finish = resolve)));
    const result = events.played(sound('me'), { own: true });
    await vi.advanceTimersByTimeAsync(LATE_AFTER_MS + 1_000);
    expect(events.getSnapshot().own).not.toBeNull();
    finish('clip');
    await result;
    vi.advanceTimersByTime(10_000 - LATE_AFTER_MS - 1_001);
    expect(events.getSnapshot().own).not.toBeNull();
    vi.advanceTimersByTime(1);
    expect(events.getSnapshot().own).toBeNull();
  });

  it('a load that fails because the call ended is not reported as a failure', async () => {
    let fail: (error: Error) => void = () => undefined;
    output.load.mockReturnValueOnce(new Promise((_, reject) => (fail = reject)));
    const result = events.received(sound());
    events.setCall(null, null, 'me');
    fail(new Error('the call ended'));
    await expect(result).resolves.toBe('badge');
  });
});

describe('entrance sounds', () => {
  const entrance = (userId = 'bo') => sound(userId, { entrance: true });

  it('plays your own from the event, with Stop, and only once', async () => {
    const payload = entrance('me');
    await events.received(payload);
    await events.received(payload);
    expect(output.start).toHaveBeenCalledTimes(1);
    expect(output.start.mock.calls[0][2]).toBe(1);
    expect(events.getSnapshot().own?.playId).toBe(payload.playId);
  });

  it('does not play an event delivered again after the first play is over', async () => {
    const payload = entrance();
    await events.received(payload);
    output.ended.get(payload.playId)!();
    vi.advanceTimersByTime(BADGE_MIN_MS);
    expect(badges()).toEqual([]);
    await events.received(payload);
    expect(output.start).toHaveBeenCalledTimes(1);
  });

  it('shows the badge only and fetches nothing with entrance sounds off, your own included', async () => {
    prefs.entrances = false;
    expect(await events.received(entrance('bo'))).toBe('badge');
    expect(await events.received(entrance('me'))).toBe('badge');
    expect(badges()).toEqual(['bo', 'me']);
    expect(output.load).not.toHaveBeenCalled();
    // A pressed sound still plays.
    await events.received(sound('cy'));
    expect(output.start).toHaveBeenCalledTimes(1);
  });

  it('silences an entrance that is playing when the switch goes off', async () => {
    const payload = entrance();
    await events.received(payload);
    prefs.entrances = false;
    events.refreshGains();
    expect(output.setGain).toHaveBeenCalledWith(payload.playId, 0);
  });

  it('ignores a blocked person entirely, but not their presses', async () => {
    events.setPeopleBlocked(new Set(['bo']));
    expect(await events.received(entrance('bo'))).toBe('ignored');
    expect(badges()).toEqual([]);
    expect(output.load).not.toHaveBeenCalled();
    await events.received(sound('bo'));
    expect(output.start).toHaveBeenCalledTimes(1);
  });

  it('stops the entrance of someone blocked while it plays', async () => {
    const payload = entrance();
    await events.received(payload);
    events.setPeopleBlocked(new Set(['bo']));
    expect(output.stop).toHaveBeenCalledWith(payload.playId);
    expect(badges()).toEqual([]);
  });

  it('fetches nothing for a muted person or at volume 0, and is silent for the server-muted', async () => {
    prefs.muted.add('bo');
    await events.received(entrance('bo'));
    prefs.volume = 0;
    await events.received(entrance('cy'));
    events.setBlocked(new Set(['dee']));
    await events.received(entrance('dee'));
    expect(output.load).not.toHaveBeenCalled();
  });
});

describe('entrance sounds during a join', () => {
  const entrance = (userId = 'me', channelId = 'next') => sound(userId, { entrance: true, channelId });
  /** The call is set: held ones are looked at a microtask later. */
  const connect = async (channelId = 'next') => {
    events.setCall(channelId, 'community', 'me');
    await vi.advanceTimersByTimeAsync(0);
  };

  beforeEach(() => {
    events.setCall(null, null, 'me');
    events.joining('next');
  });

  it('plays your own once the call is set, once, also when delivered twice and when the call flickers', async () => {
    const payload = entrance();
    events.hold(payload);
    events.hold(payload);
    expect(output.load).not.toHaveBeenCalled();
    events.setCall('next', 'community', 'me');
    events.setCall(null, null, null);
    await connect();
    await events.received(payload);
    expect(output.start).toHaveBeenCalledTimes(1);
  });

  it("plays someone else's too, but not a blocked person's", async () => {
    events.setPeopleBlocked(new Set(['foe']));
    events.hold(entrance('bo'));
    events.hold(entrance('foe'));
    await connect();
    expect(output.start).toHaveBeenCalledTimes(1);
    expect(badges()).toEqual(['bo']);
  });

  it('plays it up to 8 s after it arrived, and drops it later', async () => {
    events.hold(entrance('me'));
    vi.advanceTimersByTime(ENTRANCE_WAIT_MS);
    events.hold(entrance('bo'));
    await connect();
    expect(output.start).toHaveBeenCalledTimes(2);

    events.stopAll();
    output.start.mockClear();
    events.setCall(null, null, 'me');
    events.joining('next');
    events.hold(entrance('me'));
    vi.advanceTimersByTime(ENTRANCE_WAIT_MS + 1);
    await connect();
    expect(output.start).not.toHaveBeenCalled();
  });

  it('is cut here after 6 s, not by the stop timed for those who heard it at once', async () => {
    const payload = entrance();
    events.hold(payload);
    vi.advanceTimersByTime(5_000);
    await connect();
    events.stopped({ playId: payload.playId, userId: 'me' });
    expect(output.stop).not.toHaveBeenCalled();
    vi.advanceTimersByTime(ENTRANCE_MAX_MS - 1);
    expect(output.stop).not.toHaveBeenCalled();
    vi.advanceTimersByTime(1);
    expect(output.stop).toHaveBeenCalledWith(payload.playId);
  });

  it('keeps the badge of your own unheard entrance no longer than an entrance lasts', async () => {
    prefs.volume = 0;
    events.hold(entrance('me'));
    await connect();
    expect(badges()).toHaveLength(1);
    vi.advanceTimersByTime(ENTRANCE_MAX_MS);
    expect(badges()).toHaveLength(0);
  });

  it('keeps only entrances, only for the channel being joined', async () => {
    events.hold(sound('bo', { channelId: 'next' }));
    events.hold(entrance('bo', 'elsewhere'));
    await connect();
    await connect('elsewhere');
    expect(output.load).not.toHaveBeenCalled();
  });

  it('drops it when you leave or the join fails, and when another channel is joined', async () => {
    events.hold(entrance());
    events.joining(null);
    await connect();
    events.setCall(null, null, 'me');
    events.joining('next');
    events.hold(entrance());
    events.joining('other');
    events.joining('next');
    await connect();
    expect(output.load).not.toHaveBeenCalled();
  });

  it('follows the switch and deafen as any entrance does', async () => {
    prefs.entrances = false;
    events.hold(entrance());
    await connect();
    expect(output.load).not.toHaveBeenCalled();
    expect(badges()).toEqual(['me']);
  });
});
