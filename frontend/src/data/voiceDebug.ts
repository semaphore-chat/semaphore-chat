/**
 * The voice debug panel's data (V2f): one plain snapshot of the call — the room, your mic publication and level,
 * every remote person's microphone (subscription, track, mute, attached audio elements, volume, inbound stats and
 * quality), and the event log — refreshed once a second while the panel is open and never while it is closed.
 *
 * The snapshot's numbers are what the classic `VoiceDebugPanel` shows; the two actions are its Export and its
 * force-resubscribe. The panel itself (`screens/room/RoomDebugSheet`) only arranges this data.
 *
 * Headless: no UI imports (see the `src/data` lint block in eslint.config.js). The room arrives through the voice
 * connection, its types are `livekit-client` types only, and its source names come from
 * `features/voice/livekitEvents`.
 */
import { useCallback, useEffect, useRef, useState } from 'react';
import type { LocalTrackPublication, RemoteParticipant, RemoteTrackPublication, Room } from 'livekit-client';
import { useVoiceConnection } from '../hooks/useVoiceConnection';
import { useSpeaking } from '../hooks/useSpeaking';
import { useVoiceEventLog, type VoiceEventEntry } from '../hooks/useVoiceEventLogDef';
import {
  captureDiagnostics,
  parseInboundAudio,
  type DiagnosticsSnapshot,
  type InboundAudioStats,
} from '../features/voice/voiceDiagnostics';
import { TRACK_SOURCE } from '../features/voice/livekitEvents';
import { VOLUME_STORAGE_PREFIX } from '../constants/voice';
import { logger } from '../utils/logger';

/** How often the open panel refreshes its snapshot. */
export const VOICE_DEBUG_POLL_MS = 1_000;

export interface VoiceDebugRoom {
  state: string;
  participants: number;
  /** Your own connection quality, as LiveKit reports it for the local participant. */
  quality: string;
}

export interface VoiceDebugMic {
  /** A microphone publication exists (muted or not). */
  published: boolean;
  muted: boolean;
  hasTrack: boolean;
  speaking: boolean;
  /** Your microphone's level, 0–100, rounded (0 when there is no track or no audio context). */
  level: number;
}

export type VoiceDebugHealthSeverity = 'ok' | 'warn' | 'error';

export interface VoiceDebugHealth {
  severity: VoiceDebugHealthSeverity;
  /** One line: what the microphone state means, and what to do about it. */
  label: string;
}

export interface VoiceDebugRemote {
  identity: string;
  name: string;
  quality: string;
  micPublished: boolean;
  /** `RemoteTrackPublication.subscriptionStatus`; null when nothing is published. */
  subscription: string | null;
  hasTrack: boolean;
  /** The sender's mute; null when no microphone is published. */
  muted: boolean | null;
  speaking: boolean;
  /** How many `<audio>` elements the received track is attached to. */
  attachedElements: number;
  /** Playback volume on the received track; null when there is no track. */
  volume: number | null;
  /** The volume saved for this person in localStorage; null when there is none. */
  storedVolume: number | null;
  /** Inbound audio bitrate derived from two samples; null until a second sample exists. */
  bitrateKbps: number | null;
  audioLevel: number | null;
  /** Total audio energy — increases while audio flows. */
  energy: number | null;
  packetsReceived: number | null;
  packetsLost: number;
  jitterMs: number | null;
  rttMs: number | null;
  health: VoiceDebugHealth;
}

export interface VoiceDebugSnapshot {
  /** Null when there is no room (not in a call). */
  room: VoiceDebugRoom | null;
  mic: VoiceDebugMic;
  remotes: VoiceDebugRemote[];
  /** The event log's newest-last buffer (paused: the frozen copy). */
  events: VoiceEventEntry[];
  /** The log is frozen: Export and the log show the events from when Pause was pressed. */
  paused: boolean;
}

export const EMPTY_VOICE_DEBUG: VoiceDebugSnapshot = {
  room: null,
  mic: { published: false, muted: false, hasTrack: false, speaking: false, level: 0 },
  remotes: [],
  events: [],
  paused: false,
};

export interface VoiceDebug {
  snapshot: VoiceDebugSnapshot;
  /** Freeze the event log (the snapshot keeps the events from now); call again to resume. */
  togglePause(): void;
  clearLog(): void;
  /** Download `captureDiagnostics` JSON, as the classic panel does (and copy it, best-effort). Null on failure. */
  exportDiagnostics(): Promise<DiagnosticsSnapshot | null>;
  /** Force a fresh mic subscription for one remote person, as the classic panel's Force resubscribe. */
  resubscribeMic(identity: string): boolean;
}

/** One participant's inbound byte count and when it was read, for the bitrate delta. */
export interface VoiceDebugByteSample {
  bytes: number;
  ts: number;
}

export interface VoiceDebugSnapshotInput {
  room: Room | null;
  events: VoiceEventEntry[];
  paused: boolean;
  /** Who is speaking, by identity (the app's speaking detection). */
  speaking: ReadonlyMap<string, boolean>;
  /** Your microphone level, 0–100. */
  level: number;
  /** Previous byte samples, keyed by identity; updated in place for the next refresh. */
  previous: Map<string, VoiceDebugByteSample>;
  now?: number;
}

function localMicPublication(room: Room): LocalTrackPublication | null {
  for (const [, pub] of room.localParticipant.trackPublications) {
    if (pub.source === TRACK_SOURCE.Microphone) return pub;
  }
  return null;
}

function remoteMicPublication(participant: RemoteParticipant): RemoteTrackPublication | undefined {
  for (const [, pub] of participant.trackPublications) {
    if (pub.source === TRACK_SOURCE.Microphone) return pub as RemoteTrackPublication;
  }
  return undefined;
}

function trackVolume(pub: RemoteTrackPublication): number | undefined {
  const track = pub.track as { getVolume?: () => number } | undefined;
  if (!track || typeof track.getVolume !== 'function') return undefined;
  try {
    return track.getVolume();
  } catch {
    return undefined;
  }
}

function storedVolume(identity: string): number | null {
  try {
    const raw = localStorage.getItem(`${VOLUME_STORAGE_PREFIX}${identity}`);
    if (raw === null) return null;
    const parsed = parseFloat(raw);
    return Number.isFinite(parsed) ? parsed : null;
  } catch {
    return null;
  }
}

function healthOf(pub: RemoteTrackPublication | undefined): VoiceDebugHealth {
  if (!pub) return { severity: 'warn', label: 'No mic published — they may have joined muted' };
  if (pub.subscriptionStatus !== 'subscribed') {
    return { severity: 'error', label: `Not subscribed (${pub.subscriptionStatus}) — try Resubscribe mic` };
  }
  if (!pub.track) return { severity: 'error', label: 'Subscribed but no track yet — SFU not forwarding' };
  const attached = pub.track.attachedElements?.length ?? 0;
  if (attached === 0) return { severity: 'error', label: 'Track present but not attached to any <audio> element' };
  const volume = trackVolume(pub);
  if (volume === 0) return { severity: 'error', label: 'Track volume is 0 (deafened or muted-for-me)' };
  if (pub.isMuted) return { severity: 'ok', label: 'Healthy — sender is muted' };
  return { severity: 'ok', label: 'Healthy' };
}

async function inboundStats(pub: RemoteTrackPublication | undefined): Promise<InboundAudioStats | undefined> {
  const track = pub?.track as { getRTCStatsReport?: () => Promise<RTCStatsReport | undefined> } | undefined;
  if (!track || typeof track.getRTCStatsReport !== 'function') return undefined;
  try {
    return parseInboundAudio(await track.getRTCStatsReport());
  } catch {
    return undefined;
  }
}

/**
 * Plain async read of the current debug values (the hook's once-a-second work, usable on its own). Updates
 * `previous` with this read's byte counts so the next read can derive a bitrate.
 */
export async function readVoiceDebugSnapshot(input: VoiceDebugSnapshotInput): Promise<VoiceDebugSnapshot> {
  const { room, events, paused, speaking, level, previous } = input;
  if (!room) {
    return { room: null, mic: { ...EMPTY_VOICE_DEBUG.mic, level }, remotes: [], events, paused };
  }

  const local = room.localParticipant;
  const localMic = localMicPublication(room);
  const mic: VoiceDebugMic = {
    published: localMic !== null,
    muted: localMic?.isMuted ?? false,
    hasTrack: !!localMic?.track,
    speaking: !!local.isSpeaking,
    level,
  };

  const now = input.now ?? Date.now();
  const remotes = await Promise.all(
    Array.from(room.remoteParticipants.values()).map(async (participant): Promise<VoiceDebugRemote> => {
      const pub = remoteMicPublication(participant);
      const stats = await inboundStats(pub);
      let bitrateKbps: number | null = null;
      if (stats?.bytesReceived != null) {
        const prev = previous.get(participant.identity);
        if (prev) {
          const seconds = (now - prev.ts) / 1000;
          if (seconds > 0) bitrateKbps = ((stats.bytesReceived - prev.bytes) * 8) / 1000 / seconds;
        }
        previous.set(participant.identity, { bytes: stats.bytesReceived, ts: now });
      }
      return {
        identity: participant.identity,
        name: participant.name || participant.identity.slice(0, 12),
        quality: String(participant.connectionQuality),
        micPublished: pub !== undefined,
        subscription: pub?.subscriptionStatus ?? null,
        hasTrack: !!pub?.track,
        muted: pub ? !!pub.isMuted : null,
        speaking: speaking.get(participant.identity) ?? false,
        attachedElements: pub?.track?.attachedElements?.length ?? 0,
        volume: pub ? (trackVolume(pub) ?? null) : null,
        storedVolume: storedVolume(participant.identity),
        bitrateKbps,
        audioLevel: stats?.audioLevel ?? null,
        energy: stats?.totalAudioEnergy ?? null,
        packetsReceived: stats?.packetsReceived ?? null,
        packetsLost: stats?.packetsLost ?? 0,
        jitterMs: stats?.jitter != null ? Math.round(stats.jitter * 1000) : null,
        rttMs: stats?.rtt != null ? Math.round(stats.rtt * 1000) : null,
        health: healthOf(pub),
      };
    }),
  );

  return {
    room: {
      state: String(room.state),
      participants: room.numParticipants,
      quality: String(local.connectionQuality),
    },
    mic,
    remotes,
    events,
    paused,
  };
}

/**
 * Export the full diagnostics JSON as the classic panel does: copy it to the clipboard (best-effort) and download
 * it as `voice-diagnostics-<capturedAt>.json`. Returns the snapshot, or null if the download could not be made.
 */
export async function exportDiagnostics(
  room: Room | null,
  events: VoiceEventEntry[],
): Promise<DiagnosticsSnapshot | null> {
  try {
    const snapshot = await captureDiagnostics(room, events);
    const json = JSON.stringify(snapshot, null, 2);
    try {
      await navigator.clipboard?.writeText(json);
    } catch {
      // clipboard may be unavailable (no permission / insecure context)
    }
    const blob = new Blob([json], { type: 'application/json' });
    const url = URL.createObjectURL(blob);
    const anchor = document.createElement('a');
    anchor.href = url;
    anchor.download = `voice-diagnostics-${snapshot.capturedAt}.json`;
    document.body.appendChild(anchor);
    anchor.click();
    anchor.remove();
    URL.revokeObjectURL(url);
    return snapshot;
  } catch (error) {
    logger.error('[VoiceDebug] export failed', error);
    return null;
  }
}

/**
 * Force a fresh subscription to `identity`'s microphone: toggle the SDK's subscribed flag false→true so a new
 * SUBSCRIBE message goes to the SFU even when the client believes it is already subscribed (the classic panel's
 * Force resubscribe). Returns whether a microphone publication was found.
 */
export function resubscribeMic(room: Room | null, identity: string): boolean {
  const participant = room?.remoteParticipants.get(identity);
  if (!participant) return false;
  let found = false;
  for (const [, pub] of participant.trackPublications) {
    if (pub.source !== TRACK_SOURCE.Microphone) continue;
    const remote = pub as RemoteTrackPublication;
    if (typeof remote.setSubscribed !== 'function') continue;
    if (remote.isSubscribed) remote.setSubscribed(false);
    remote.setSubscribed(true);
    found = true;
  }
  return found;
}

/** A microphone analyser for the level meter, reused across refreshes while the same media track is live. */
interface MicMeter {
  track: MediaStreamTrack;
  context: AudioContext;
  analyser: AnalyserNode;
}

function localMicTrack(room: Room | null): MediaStreamTrack | null {
  if (!room) return null;
  const pub = localMicPublication(room);
  return pub?.track?.mediaStreamTrack ?? null;
}

/** Samples the microphone's level once (0–100), rebuilding the analyser only when the track changes. */
function sampleMicLevel(meter: { current: MicMeter | null }, track: MediaStreamTrack | null): number {
  if (!track || typeof AudioContext === 'undefined') return 0;
  let current = meter.current;
  if (current !== null && current.track !== track) {
    void current.context.close().catch(() => undefined);
    meter.current = null;
    current = null;
  }
  if (current === null) {
    try {
      const context = new AudioContext();
      const analyser = context.createAnalyser();
      analyser.fftSize = 256;
      analyser.smoothingTimeConstant = 0.8;
      context.createMediaStreamSource(new MediaStream([track])).connect(analyser);
      current = { track, context, analyser };
      meter.current = current;
    } catch {
      return 0;
    }
  }
  try {
    const data = new Uint8Array(current.analyser.frequencyBinCount);
    current.analyser.getByteFrequencyData(data);
    let sum = 0;
    for (let i = 0; i < data.length; i++) sum += data[i];
    const average = sum / data.length;
    return Math.round(Math.min(100, (average / 255) * 100 * 2));
  } catch {
    return 0;
  }
}

/**
 * The debug sheet's data: a snapshot refreshed once a second while `open`, and not at all while it is closed. The
 * event log is live (through the always-mounted provider) and freezes on Pause.
 */
export function useVoiceDebug(open: boolean): VoiceDebug {
  const { state } = useVoiceConnection();
  const room = state.room ?? null;
  const log = useVoiceEventLog();
  const { speakingMap } = useSpeaking();

  const [snapshot, setSnapshot] = useState<VoiceDebugSnapshot>(EMPTY_VOICE_DEBUG);
  const pausedRef = useRef<VoiceEventEntry[] | null>(null);
  const eventsRef = useRef<VoiceEventEntry[]>(log?.events ?? []);
  const speakingRef = useRef<ReadonlyMap<string, boolean>>(speakingMap);
  const previousRef = useRef(new Map<string, VoiceDebugByteSample>());
  const meterRef = useRef<MicMeter | null>(null);

  eventsRef.current = log?.events ?? [];
  speakingRef.current = speakingMap;

  const build = useCallback(async (): Promise<VoiceDebugSnapshot> => {
    const level = sampleMicLevel(meterRef, localMicTrack(room));
    return readVoiceDebugSnapshot({
      room,
      events: pausedRef.current ?? eventsRef.current,
      paused: pausedRef.current !== null,
      speaking: speakingRef.current,
      level,
      previous: previousRef.current,
    });
  }, [room]);

  useEffect(() => {
    if (!open || !room) return;
    let live = true;
    const previous = previousRef.current;
    const tick = async () => {
      const next = await build();
      if (live) setSnapshot(next);
    };
    void tick();
    const timer = setInterval(() => void tick(), VOICE_DEBUG_POLL_MS);
    return () => {
      live = false;
      clearInterval(timer);
      if (meterRef.current !== null) {
        void meterRef.current.context.close().catch(() => undefined);
        meterRef.current = null;
      }
      previous.clear();
    };
  }, [open, room, build]);

  const togglePause = useCallback(() => {
    if (pausedRef.current === null) {
      pausedRef.current = eventsRef.current;
      setSnapshot((current) => ({ ...current, paused: true, events: eventsRef.current }));
    } else {
      pausedRef.current = null;
      setSnapshot((current) => ({ ...current, paused: false, events: eventsRef.current }));
    }
  }, []);

  const clearLog = useCallback(() => {
    log?.clear();
    pausedRef.current = null;
    setSnapshot((current) => ({ ...current, paused: false, events: [] }));
  }, [log]);

  const exportNow = useCallback(
    () => exportDiagnostics(room, pausedRef.current ?? eventsRef.current),
    [room],
  );

  const resubscribe = useCallback((identity: string) => resubscribeMic(room, identity), [room]);

  return {
    snapshot,
    togglePause,
    clearLog,
    exportDiagnostics: exportNow,
    resubscribeMic: resubscribe,
  };
}
