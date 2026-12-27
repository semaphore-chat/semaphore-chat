/**
 * The audio of soundboard events (#1309): one AudioContext, a gain per playing sound and a master gain for the
 * overall volume and deafen, on the chosen speaker. Also the preload caches, and the app's one `soundEvents`.
 */
import { fetchWithSession } from '../../utils/authenticatedFetch';
import { getApiUrl } from '../../config/env';
import { logger } from '../../utils/logger';
import { SoundEvents, type SoundOutput } from './soundEvents';
import { getEntranceSoundsOn, getSoundboardVolume } from './soundboardVolume';
import { getStoredVolumePercent, isSoundboardMuted } from './volumeStorage';
import { TRACK_SOURCE } from './livekitEvents';

/** Encoded bytes kept (and the most preloaded), and decoded audio kept; least recently used goes first. */
export const ENCODED_LIMIT_BYTES = 8 * 1024 * 1024;
export const DECODED_LIMIT_BYTES = 32 * 1024 * 1024;
/** The upload limit: what a sound may take of the encoded cache. */
const MAX_SOUND_BYTES = 1024 * 1024;
/** How long to wait for a suspended context (autoplay blocked) before the sound is given up. */
export const RESUME_WAIT_MS = 2_000;

class ByteCache<T> {
  private readonly items = new Map<string, { value: T; size: number }>();
  private total = 0;
  constructor(private readonly limit: number) {}

  get(key: string): T | undefined {
    const item = this.items.get(key);
    if (!item) return undefined;
    this.items.delete(key);
    this.items.set(key, item);
    return item.value;
  }

  set(key: string, value: T, size: number): void {
    this.delete(key);
    this.items.set(key, { value, size });
    this.total += size;
    for (const oldest of this.items.keys()) {
      if (this.total <= this.limit) break;
      this.delete(oldest);
    }
  }

  delete(key: string): void {
    const item = this.items.get(key);
    if (!item) return;
    this.total -= item.size;
    this.items.delete(key);
  }

  fits(size: number): boolean {
    return this.total + size <= this.limit;
  }

  clear(): void {
    this.items.clear();
    this.total = 0;
  }
}

export async function fetchSoundBytes(fileId: string): Promise<ArrayBuffer> {
  const response = await fetchWithSession(getApiUrl(`/file/${fileId}`));
  if (!response.ok) {
    throw new Error(`Failed to fetch soundboard sound (${response.status})`);
  }
  return response.arrayBuffer();
}

export class SoundEventPlayer implements SoundOutput<AudioBuffer> {
  private context: AudioContext | null = null;
  private master: GainNode | null = null;
  private analyser: AnalyserNode | null = null;
  private readonly playing = new Map<string, { source: AudioBufferSourceNode; gain: GainNode }>();
  private readonly encoded = new ByteCache<ArrayBuffer>(ENCODED_LIMIT_BYTES);
  private readonly decoded = new ByteCache<AudioBuffer>(DECODED_LIMIT_BYTES);
  private readonly fetching = new Map<string, Promise<ArrayBuffer>>();
  private masterLevel = 1;
  private startCount = 0;
  private sinkId = '';
  /** The chosen speaker where AudioContext has no `setSinkId` (Firefox): the master gain plays through this. */
  private speaker: HTMLAudioElement | null = null;
  /** Bumped by dispose(): a fetch that finishes afterwards is not kept. */
  private generation = 0;

  private ensureContext(): AudioContext {
    if (!this.context || this.context.state === 'closed') {
      const Ctor =
        window.AudioContext ||
        (window as unknown as { webkitAudioContext: typeof AudioContext }).webkitAudioContext;
      this.context = new Ctor();
      this.master = this.context.createGain();
      this.master.gain.value = this.masterLevel;
      this.analyser = this.context.createAnalyser();
      this.master.connect(this.analyser);
      this.master.connect(this.context.destination);
      this.applySink();
    }
    return this.context;
  }

  /** Two requests for one file share one fetch. */
  private bytes(fileId: string): Promise<ArrayBuffer> {
    const cached = this.encoded.get(fileId);
    if (cached) return Promise.resolve(cached);
    const running = this.fetching.get(fileId);
    if (running) return running;
    const generation = this.generation;
    const promise = fetchSoundBytes(fileId)
      .then((bytes) => {
        if (generation === this.generation) this.encoded.set(fileId, bytes, bytes.byteLength);
        return bytes;
      })
      .finally(() => {
        if (this.fetching.get(fileId) === promise) this.fetching.delete(fileId);
      });
    this.fetching.set(fileId, promise);
    return promise;
  }

  async load(fileId: string): Promise<AudioBuffer> {
    const ready = this.decoded.get(fileId);
    if (ready) return ready;
    const generation = this.generation;
    // After a leave, nothing may open a new context or keep a clip.
    const assertInCall = () => {
      if (generation !== this.generation) throw new Error('The call ended while the sound was loading');
    };
    const bytes = await this.bytes(fileId);
    assertInCall();
    // decodeAudioData detaches what it is given: decode a copy.
    const buffer = await this.ensureContext().decodeAudioData(bytes.slice(0));
    assertInCall();
    this.decoded.set(fileId, buffer, buffer.length * buffer.numberOfChannels * 4);
    return buffer;
  }

  /** Fetches the encoded bytes if there is room for another sound. False: full, stop preloading. */
  async preload(fileId: string): Promise<boolean> {
    if (this.encoded.get(fileId)) return true;
    if (!this.encoded.fits(MAX_SOUND_BYTES)) return false;
    await this.bytes(fileId);
    return true;
  }

  duration(clip: AudioBuffer): number {
    return clip.duration;
  }

  forget(fileId: string): void {
    this.encoded.delete(fileId);
    this.decoded.delete(fileId);
  }

  async resume(): Promise<boolean> {
    const context = this.ensureContext();
    if (this.speaker?.paused) {
      try {
        await this.speaker.play();
      } catch {
        return false;
      }
    }
    if (context.state === 'running') return true;
    let timer: ReturnType<typeof setTimeout> | undefined;
    await Promise.race([
      context.resume().catch(() => undefined),
      new Promise<void>((resolve) => {
        timer = setTimeout(resolve, RESUME_WAIT_MS);
      }),
    ]);
    clearTimeout(timer);
    return (context.state as AudioContextState) === 'running';
  }

  start(key: string, clip: AudioBuffer, level: number, onEnded: () => void): void {
    const context = this.ensureContext();
    const source = context.createBufferSource();
    const gain = context.createGain();
    source.buffer = clip;
    gain.gain.value = level;
    source.connect(gain);
    gain.connect(this.master!);
    source.onended = () => {
      this.playing.delete(key);
      gain.disconnect();
      onEnded();
    };
    this.playing.set(key, { source, gain });
    this.startCount += 1;
    source.start();
  }

  setGain(key: string, level: number): void {
    const sound = this.playing.get(key);
    if (sound) sound.gain.gain.value = level;
  }

  stop(key: string): void {
    const sound = this.playing.get(key);
    if (!sound) return;
    this.playing.delete(key);
    sound.source.onended = null;
    try {
      sound.source.stop();
    } catch {
      // already stopped
    }
    sound.gain.disconnect();
  }

  /** The master gain: overall volume, silent while deafened (sounds keep running underneath). */
  setOutput(volume: number, deafened: boolean): void {
    this.masterLevel = deafened ? 0 : volume / 100;
    if (this.master) this.master.gain.value = this.masterLevel;
  }

  /** The chosen speaker; `''` or `'default'` is the system's. */
  setSink(deviceId: string | null | undefined): void {
    this.sinkId = !deviceId || deviceId === 'default' ? '' : deviceId;
    this.applySink();
  }

  private applySink(): void {
    const context = this.context as (AudioContext & { setSinkId?: (id: string) => Promise<void>; sinkId?: unknown }) | null;
    if (!context) return;
    if (!context.setSinkId) {
      this.applyElementSink(context);
      return;
    }
    if ((context.sinkId ?? '') === this.sinkId) return;
    context.setSinkId(this.sinkId).catch((error: unknown) => {
      logger.warn('[Soundboard] Could not use the chosen speaker', error);
    });
  }

  /** Without `AudioContext.setSinkId`: once a speaker is chosen, play through an <audio> element that has it. */
  private applyElementSink(context: AudioContext): void {
    if (!this.master || !('setSinkId' in HTMLMediaElement.prototype)) return;
    if (!this.speaker) {
      if (!this.sinkId) return;
      const stream = context.createMediaStreamDestination();
      this.speaker = new Audio();
      this.speaker.srcObject = stream.stream;
      this.master.disconnect(context.destination);
      this.master.connect(stream);
    }
    const warn = (error: unknown) => logger.warn('[Soundboard] Could not use the chosen speaker', error);
    this.speaker.setSinkId(this.sinkId).catch(warn);
    this.speaker.play().catch(warn);
  }

  /** How many sounds have started here (the E2E test hook). */
  starts(): number {
    return this.startCount;
  }

  /** What is being played right now, 0 to 1 (the E2E test hook). */
  level(): number {
    if (!this.analyser) return 0;
    const samples = new Float32Array(this.analyser.fftSize);
    this.analyser.getFloatTimeDomainData(samples);
    return Math.sqrt(samples.reduce((sum, value) => sum + value * value, 0) / samples.length);
  }

  /** The call is over: stop, close and drop the caches. */
  dispose(): void {
    this.generation += 1;
    for (const key of [...this.playing.keys()]) this.stop(key);
    this.fetching.clear();
    this.encoded.clear();
    this.decoded.clear();
    if (this.speaker) {
      this.speaker.pause();
      this.speaker.srcObject = null;
      this.speaker = null;
    }
    const context = this.context;
    this.context = null;
    this.master = null;
    this.analyser = null;
    if (context && context.state !== 'closed') {
      context.close().catch((error: unknown) => logger.warn('[Soundboard] Failed to close AudioContext', error));
    }
  }
}

export const soundEventPlayer = new SoundEventPlayer();

export const soundEvents = new SoundEvents<AudioBuffer>(
  soundEventPlayer,
  {
    volume: getSoundboardVolume,
    muted: isSoundboardMuted,
    userPercent: (userId) => getStoredVolumePercent(userId, TRACK_SOURCE.Microphone) ?? 100,
    entrances: getEntranceSoundsOn,
  },
  (message, error) => logger.warn(`[Soundboard] ${message}`, error),
);
