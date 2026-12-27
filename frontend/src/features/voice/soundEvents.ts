/**
 * Which soundboard sounds play in this call, and who is shown as playing one (#1309): the rules, without React,
 * Web Audio or livekit-client. `soundEventPlayer.ts` supplies the audio and the singleton; `useSoundboardEvents`
 * feeds it the socket events; `voiceActions` feeds it your own presses (from the POST's answer, never the event).
 */
import type {
  SoundboardSoundPlayedPayload,
  SoundboardSoundStoppedPayload,
} from '@semaphore-chat/shared';

/** A sound that could not start within this long of its event is dropped: out of context is worse than none. */
export const LATE_AFTER_MS = 2_000;
/** A badge stays at least this long. */
export const BADGE_MIN_MS = 2_000;
/** Sounds of different people that overlap; one more replaces the oldest. */
export const MAX_SOUNDS = 8;
/** The upload limit of a sound's length: how long your own stays stoppable when its length is not known here. */
export const MAX_SOUND_MS = 30_000;
/** An entrance is heard for this long: the server stops it then. */
export const ENTRANCE_MAX_MS = 6_000;
/** An entrance that arrived while you were still joining is played up to this long after it arrived. */
export const ENTRANCE_WAIT_MS = 8_000;
/** How many play ids are remembered, so an event delivered twice plays once. */
export const SEEN_PLAYS = 64;

export interface SoundOutput<Clip> {
  load(fileId: string): Promise<Clip>;
  /** The clip's length in seconds. */
  duration(clip: Clip): number;
  /** Resolves true once audio can actually be heard (an autoplay-blocked context never does). */
  resume(): Promise<boolean>;
  start(key: string, clip: Clip, gain: number, onEnded: () => void): void;
  setGain(key: string, gain: number): void;
  stop(key: string): void;
}

export interface SoundPrefs {
  /** The overall soundboard volume, 0 to 100. */
  volume(): number;
  /** "Mute soundboard" for this person. */
  muted(userId: string): boolean;
  /** Your voice volume for this person, 0 to 200. */
  userPercent(userId: string): number;
  /** "Play entrance sounds". */
  entrances(): boolean;
}

export interface SoundBadge {
  playId: string;
  name: string;
  emoji: string | null;
}

export interface SoundEventsSnapshot {
  badges: ReadonlyMap<string, SoundBadge>;
  /** Your own sound that is playing, for the board's Stop. */
  own: { playId: string; soundId: string; channelId: string } | null;
  /** The server said to wait (429): the board's buttons are off. */
  coolingDown: boolean;
}

export interface PlayOptions {
  /** Your own press, from the POST's answer. */
  own?: boolean;
  /** `carrier: 'track'`: your own track play elsewhere; the entry lasts until it ends, and removing it stops it. */
  track?: { ended: Promise<unknown>; stop: () => void };
  /**
   * An entrance held during the join, played from the start: the server's stop is timed for those who heard it at
   * once, so it is cut here instead, after `ENTRANCE_MAX_MS`.
   */
  held?: boolean;
}

/** `failed`: the file could not be fetched or decoded. `badge`: shown but deliberately not played here. */
export type PlayResult = 'played' | 'badge' | 'ignored' | 'failed';

interface Entry {
  payload: SoundboardSoundPlayedPayload;
  own: boolean;
  /** Sounding (in the output, or as your own track). */
  audible: boolean;
  /** Audible through the output here, so it counts towards MAX_SOUNDS. */
  inOutput: boolean;
  /** It sounded and is over; only the badge is left. */
  finished: boolean;
  minElapsed: boolean;
  arrived: number;
  /** How long after `arrived` the entry is kept while it does not sound here. */
  keepMs: number;
  timer: ReturnType<typeof setTimeout> | undefined;
  stopTrack?: () => void;
  /** See `PlayOptions.held`. */
  held: boolean;
  cutTimer?: ReturnType<typeof setTimeout>;
}

export class SoundEvents<Clip> {
  private channelId: string | null = null;
  private communityId: string | null = null;
  private selfId: string | null = null;
  private blocked: ReadonlySet<string> = new Set();
  private peopleBlocked: ReadonlySet<string> = new Set();
  private readonly seen: string[] = [];
  /** The channel a join is under way for, and the entrances that arrived for it, by play id. */
  private joiningId: string | null = null;
  private readonly held = new Map<string, { payload: SoundboardSoundPlayedPayload; arrived: number }>();
  /** One entry per person: a newer play replaces their last one. Insertion order is age. */
  private readonly entries = new Map<string, Entry>();
  private readonly listeners = new Set<() => void>();
  private cooldownTimer: ReturnType<typeof setTimeout> | null = null;
  private snapshot: SoundEventsSnapshot = { badges: new Map(), own: null, coolingDown: false };

  constructor(
    private readonly output: SoundOutput<Clip>,
    private readonly prefs: SoundPrefs,
    private readonly onError: (message: string, error: unknown) => void = () => undefined,
  ) {}

  /** The call you are in (`null`: none, which stops everything). */
  setCall(channelId: string | null, communityId: string | null, selfId: string | null): void {
    if (channelId !== this.channelId) this.stopAll();
    this.channelId = channelId;
    this.communityId = communityId;
    this.selfId = selfId;
    // A microtask later: React may set, clear and set the call again within one commit (StrictMode).
    if (this.held.size > 0) queueMicrotask(() => this.playHeld());
  }

  /**
   * A join of this channel is under way (`null`: none, because you left or it failed). Entrances held for another
   * channel are dropped.
   */
  joining(channelId: string | null): void {
    if (channelId === null || channelId !== this.joiningId) this.held.clear();
    this.joiningId = channelId;
  }

  /**
   * `soundboardSoundPlayed` while a join is under way: the server plays your entrance a second after LiveKit's join,
   * which can be before the microphone is open and the call is set. Kept for `setCall`.
   */
  hold(payload: SoundboardSoundPlayedPayload): void {
    const { channelId, playId, entrance } = payload;
    if (entrance !== true || channelId !== this.joiningId || channelId === this.channelId) return;
    if (!this.held.has(playId)) this.held.set(playId, { payload, arrived: Date.now() });
  }

  /** People you know to be server-muted: their sounds stop, and new ones don't start. */
  setBlocked(userIds: ReadonlySet<string>): void {
    this.blocked = userIds;
    for (const userId of userIds) this.stopUser(userId);
  }

  /** People on your block list: their entrance sounds don't play or show. Their presses are not affected. */
  setPeopleBlocked(userIds: ReadonlySet<string>): void {
    this.peopleBlocked = userIds;
    let changed = false;
    for (const [userId, entry] of [...this.entries]) {
      if (entry.payload.entrance && userIds.has(userId)) changed = this.remove(userId) || changed;
    }
    if (changed) this.publish();
  }

  /**
   * `soundboardSoundPlayed`: your own press is ignored (the POST's answer played it). Your own entrance has no
   * POST: the event is what plays it.
   */
  received(payload: SoundboardSoundPlayedPayload, options: Pick<PlayOptions, 'held'> = {}): Promise<PlayResult> {
    const { userId, playId } = payload;
    const own = userId === this.selfId;
    const entrance = payload.entrance === true;
    if (this.channelId === null || payload.channelId !== this.channelId || (own && !entrance)) {
      return Promise.resolve('ignored');
    }
    if (this.seen.includes(playId)) return Promise.resolve('ignored');
    this.seen.push(playId);
    if (this.seen.length > SEEN_PLAYS) this.seen.shift();
    if (entrance && !own && this.peopleBlocked.has(userId)) return Promise.resolve('ignored');
    return this.played(payload, { ...options, own });
  }

  async played(payload: SoundboardSoundPlayedPayload, options: PlayOptions = {}): Promise<PlayResult> {
    const { userId, playId } = payload;
    const own = options.own === true;
    if (!own && this.blocked.has(userId)) return 'ignored';
    if (this.entries.get(userId)?.payload.playId === playId) return 'ignored';
    this.remove(userId);

    const arrived = Date.now();
    const entry: Entry = {
      payload,
      own,
      audible: false,
      inOutput: false,
      finished: false,
      minElapsed: false,
      arrived,
      // Everyone else hears your press even when you don't, so Stop must outlast the badge's minimum.
      keepMs: own && payload.carrier === 'event' ? (payload.entrance ? ENTRANCE_MAX_MS : MAX_SOUND_MS) : BADGE_MIN_MS,
      timer: undefined,
      held: options.held === true,
    };
    this.entries.set(userId, entry);
    this.arm(entry, BADGE_MIN_MS);

    if (payload.carrier === 'track') {
      if (options.track) {
        entry.audible = true;
        entry.stopTrack = options.track.stop;
        void options.track.ended.finally(() => this.ended(entry));
      }
      this.publish();
      return 'badge';
    }
    this.publish();

    // Volume 0, this person muted, or entrance sounds off: the badge only, and no fetch.
    if (this.prefs.volume() === 0 || (!own && this.prefs.muted(userId)) || this.entranceOff(payload)) return 'badge';

    let clip: Clip;
    let audioRuns: boolean;
    try {
      clip = await this.output.load(payload.fileId);
      if (own && this.isCurrent(entry)) {
        // The length is known now: keep your own until the others are done hearing it.
        entry.keepMs = Math.max(BADGE_MIN_MS, this.output.duration(clip) * 1000);
        if (entry.minElapsed) this.arm(entry, entry.keepMs);
      }
      if (!this.isCurrent(entry) || Date.now() - arrived > LATE_AFTER_MS) return 'badge';
      audioRuns = await this.output.resume();
    } catch (error) {
      // Stopped or left meanwhile: nothing went wrong that anyone should hear about.
      if (!this.isCurrent(entry)) return 'badge';
      this.onError(`Could not load the soundboard sound ${payload.fileId}`, error);
      return 'failed';
    }
    // Stopped, replaced or left meanwhile; too late; or the browser still blocks audio.
    if (!audioRuns || !this.isCurrent(entry) || Date.now() - arrived > LATE_AFTER_MS) return 'badge';

    const playing = [...this.entries.values()].filter((other) => other.inOutput);
    if (playing.length >= MAX_SOUNDS) this.drop(playing[0]);
    entry.audible = true;
    entry.inOutput = true;
    this.output.start(playId, clip, this.gainFor(entry), () => this.ended(entry));
    if (entry.held) entry.cutTimer = setTimeout(() => this.drop(entry), ENTRANCE_MAX_MS);
    this.publish();
    return 'played';
  }

  /** Stops only the play named by both `playId` and `userId`. A held entrance has its own end (`PlayOptions.held`). */
  stopped({ playId, userId }: Pick<SoundboardSoundStoppedPayload, 'playId' | 'userId'>): void {
    const entry = this.entries.get(userId);
    if (entry?.payload.playId === playId && !entry.held) this.stopUser(userId);
  }

  stopUser(userId: string): void {
    if (this.remove(userId)) this.publish();
  }

  /** `userTimedOut`: only for the community of this call. */
  timedOut({ userId, communityId }: { userId: string; communityId: string }): void {
    if (communityId === this.communityId) this.stopUser(userId);
  }

  stopAll(): void {
    for (const userId of [...this.entries.keys()]) this.remove(userId);
    if (this.cooldownTimer !== null) clearTimeout(this.cooldownTimer);
    this.cooldownTimer = null;
    this.publish();
  }

  /** A volume or "Mute soundboard" changed: applies to the sounds already playing. */
  refreshGains(): void {
    for (const entry of this.entries.values()) {
      if (entry.inOutput) this.output.setGain(entry.payload.playId, this.gainFor(entry));
    }
  }

  setCooldown(ms: number): void {
    if (this.cooldownTimer !== null) clearTimeout(this.cooldownTimer);
    this.cooldownTimer = setTimeout(() => {
      this.cooldownTimer = null;
      this.publish();
    }, ms);
    this.publish();
  }

  subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  };

  getSnapshot = (): SoundEventsSnapshot => this.snapshot;

  private playHeld(): void {
    for (const [playId, { payload, arrived }] of [...this.held]) {
      if (payload.channelId !== this.channelId) continue;
      this.held.delete(playId);
      if (Date.now() - arrived <= ENTRANCE_WAIT_MS) void this.received(payload, { held: true });
    }
    if (this.joiningId === this.channelId) this.joiningId = null;
  }

  /** Looks at the entry again `at` ms after it arrived: drop it, unless it sounds or is still to be kept. */
  private arm(entry: Entry, at: number): void {
    clearTimeout(entry.timer);
    entry.timer = setTimeout(() => {
      const age = Date.now() - entry.arrived;
      if (age >= BADGE_MIN_MS) entry.minElapsed = true;
      if (entry.audible) return;
      if (age < entry.keepMs) this.arm(entry, entry.keepMs);
      else this.drop(entry);
    }, Math.max(0, at - (Date.now() - entry.arrived)));
  }

  private gainFor(entry: Entry): number {
    const { userId } = entry.payload;
    if (this.entranceOff(entry.payload)) return 0;
    if (entry.own) return 1;
    return this.prefs.muted(userId) ? 0 : this.prefs.userPercent(userId) / 100;
  }

  private entranceOff(payload: SoundboardSoundPlayedPayload): boolean {
    return payload.entrance === true && !this.prefs.entrances();
  }

  private isCurrent(entry: Entry): boolean {
    return this.entries.get(entry.payload.userId) === entry;
  }

  private ended(entry: Entry): void {
    if (!this.isCurrent(entry)) return;
    entry.audible = false;
    entry.inOutput = false;
    entry.finished = true;
    if (entry.minElapsed) this.drop(entry);
    else this.publish();
  }

  private drop(entry: Entry): void {
    if (this.isCurrent(entry)) this.stopUser(entry.payload.userId);
  }

  private remove(userId: string): boolean {
    const entry = this.entries.get(userId);
    if (!entry) return false;
    this.entries.delete(userId);
    clearTimeout(entry.timer);
    clearTimeout(entry.cutTimer);
    if (entry.inOutput) this.output.stop(entry.payload.playId);
    if (entry.audible) entry.stopTrack?.();
    return true;
  }

  private publish(): void {
    const badges = new Map<string, SoundBadge>();
    let own: SoundEventsSnapshot['own'] = null;
    for (const [userId, entry] of this.entries) {
      const { playId, name, emoji, soundId, channelId } = entry.payload;
      badges.set(userId, { playId, name, emoji });
      // Your press stays stoppable while it loads and while it sounds.
      if (entry.own && !entry.finished) own = { playId, soundId, channelId };
    }
    this.snapshot = { badges, own, coolingDown: this.cooldownTimer !== null };
    for (const listener of this.listeners) listener();
  }
}
