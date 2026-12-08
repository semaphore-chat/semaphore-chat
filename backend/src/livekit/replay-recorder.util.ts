/**
 * The backend's side of the replay recorder's Redis contract (see
 * recorder/README.md) and how the recorder shows up in LiveKit rooms.
 */
import { UnprocessableEntityException } from '@nestjs/common';
import { ErrorCode } from '@semaphore-chat/shared';

/** Prefix of every key the recorder and the backend share. */
export const RECORDER_KEY_PREFIX = 'replay:rec:';

export const recorderKeys = {
  /** hash: session id -> spec JSON (the recordings the backend wants) */
  want: `${RECORDER_KEY_PREFIX}want`,
  /** pub/sub: published after `want` changes */
  changed: `${RECORDER_KEY_PREFIX}changed`,
  /** stream of recorder events */
  events: `${RECORDER_KEY_PREFIX}events`,
  /** heartbeat of one recorder: `node:<recorder id>` */
  nodePattern: `${RECORDER_KEY_PREFIX}node:*`,
  lease: (sessionId: string) => `${RECORDER_KEY_PREFIX}lease:${sessionId}`,
  epoch: (sessionId: string) => `${RECORDER_KEY_PREFIX}epoch:${sessionId}`,
  open: (sessionId: string) => `${RECORDER_KEY_PREFIX}open:${sessionId}`,
};

/** Lease value a recorder leaves when the share ended on its own. */
export const RECORDER_LEASE_ENDED = 'ended';

/** What the backend asks a recorder to record (one `want` entry). */
export interface RecorderSpec {
  sessionId: string;
  room: string;
  participantIdentity: string;
  videoTrackSid: string;
  audioTrackSid?: string;
  /** The session's directory, relative to the recorder's output path */
  dir: string;
  chunkSeconds: number;
}

/** A recorder's heartbeat (`node:<id>`). */
export interface RecorderHeartbeat {
  active: number;
  capacity: number;
}

/**
 * Identity prefix of the recorder's LiveKit participants
 * (`replay-recorder-<session id>`). User participants are user ids (UUIDs,
 * see LivekitController.participantOf), so they never start with it, and
 * LivekitService.generateToken refuses to mint one that does.
 */
export const REPLAY_RECORDER_IDENTITY_PREFIX = 'replay-recorder-';

export function hasRecorderIdentity(identity: string | undefined): boolean {
  return !!identity && identity.startsWith(REPLAY_RECORDER_IDENTITY_PREFIX);
}

/** The parts of a LiveKit ParticipantInfo the recorder check reads. */
export interface ParticipantLike {
  identity?: string;
  permission?: {
    hidden?: boolean;
    canPublish?: boolean;
    canPublishData?: boolean;
  };
}

/**
 * Whether a participant is the replay recorder: the recorder's identity
 * prefix AND the recorder's grant (hidden, can't publish media or data).
 * Only a token signed with the LiveKit API secret can carry that grant, and
 * the backend never mints one, so the prefix alone is no pass: a participant
 * with the prefix that can publish or isn't hidden is not the recorder (see
 * the participant_joined webhook, which removes it).
 */
export function isReplayRecorderParticipant(
  participant: ParticipantLike | undefined,
): boolean {
  if (!participant || !hasRecorderIdentity(participant.identity)) return false;
  const p = participant.permission;
  return !!p && p.hidden === true && !p.canPublish && !p.canPublishData;
}

/** Consumer group of the backend on the recorder's events stream. */
export const RECORDER_EVENTS_GROUP = 'backend';

/** One recorder event, its fields as strings (recorder/README.md). */
export type RecorderEvent = Record<string, string>;

/** A recording's video codec: VP8 chunks are WebM, H.264 chunks Matroska. */
export type ReplayVideoCodec = 'vp8' | 'h264';

/** The audio that goes with each video codec in a chunk. */
const CHUNK_FORMATS: Record<
  ReplayVideoCodec,
  { extension: string; audioCodec: string }
> = {
  vp8: { extension: '.webm', audioCodec: 'opus' },
  h264: { extension: '.mkv', audioCodec: 'aac' },
};

/**
 * The codec of a recorder record or a published track: 'h264' for H.264,
 * anything else (absent: records from before H.264) 'vp8'.
 */
export function videoCodecOf(
  value: string | null | undefined,
): ReplayVideoCodec {
  const codec = (value ?? '').toLowerCase().replace(/^video\//, '');
  return codec === 'h264' ? 'h264' : 'vp8';
}

/**
 * The codec of a published track's MIME type (or a codec name) when it is
 * one the recorder records; null when it is empty or anything else.
 */
export function knownVideoCodec(
  value: string | null | undefined,
): ReplayVideoCodec | null {
  const codec = (value ?? '').toLowerCase().replace(/^video\//, '');
  return codec === 'h264' || codec === 'vp8' ? codec : null;
}

/**
 * Replay records H.264 shares only. A known codec that isn't H.264 (or a
 * chunk whose codec isn't) is refused with a 422 clients already handle.
 * `undefined`/`null` is still unknown and allowed.
 */
export function assertH264Codec(value: string | null | undefined): void {
  if (value === null || value === undefined || value === '') return;
  if (videoCodecOf(value) === 'h264') return;
  throw new UnprocessableEntityException(REPLAY_UNSUPPORTED_CODEC_MESSAGE, {
    description: 'Unprocessable Entity',
    errorCode: ErrorCode.REPLAY_UNSUPPORTED_CODEC,
  });
}

/** The message clients show for a share replay can't record. */
export const REPLAY_UNSUPPORTED_CODEC_MESSAGE =
  'Replay needs an H.264 screen share. Update the app, or use a browser that can send H.264.';

/** A `chunk` event, checked and parsed (the fields of a ReplayChunk row). */
export interface RecorderChunk {
  seq: number;
  filename: string;
  startSeconds: number;
  /** null for a chunk recovered after a crash (read from the file) */
  durationSeconds: number | null;
  width: number;
  height: number;
  hasAudio: boolean;
  sync: string;
  epochSync: string;
  recovered: boolean;
  recorder: string | null;
  codec: ReplayVideoCodec;
  audioCodec: string;
  /** H.264: identifies the chunk's parameter sets */
  spsHash: string | null;
}

/**
 * Parse a `chunk` event; null when it is malformed. The file name must be a
 * plain name, so it can only point inside the session's directory, ending in
 * its codec's extension: `.webm` for VP8 (also when `codec` is absent),
 * `.mkv` for H.264. Other codecs, and audio other than the codec's (Opus
 * with VP8, AAC with H.264), are refused.
 */
export function parseChunkEvent(event: RecorderEvent): RecorderChunk | null {
  const seq = Number(event.seq);
  const startSeconds = Number(event.startSeconds);
  const durationSeconds =
    event.durationSeconds !== undefined ? Number(event.durationSeconds) : null;
  const width = Number(event.width);
  const height = Number(event.height);
  const file = event.file ?? '';
  const codec = event.codec || 'vp8';
  const format =
    codec === 'vp8' || codec === 'h264' ? CHUNK_FORMATS[codec] : undefined;
  const audioCodec = event.audioCodec || format?.audioCodec;
  if (
    !format ||
    audioCodec !== format.audioCodec ||
    !Number.isInteger(seq) ||
    seq < 0 ||
    !Number.isFinite(startSeconds) ||
    (durationSeconds !== null &&
      !(Number.isFinite(durationSeconds) && durationSeconds > 0)) ||
    !Number.isInteger(width) ||
    !Number.isInteger(height) ||
    !file ||
    file.includes('/') ||
    file.includes('\\') ||
    file.startsWith('.') ||
    !file.endsWith(format.extension)
  ) {
    return null;
  }
  return {
    seq,
    filename: file,
    startSeconds,
    durationSeconds,
    width,
    height,
    hasAudio: event.hasAudio === 'true',
    sync: event.sync || 'sr',
    epochSync: event.epochSync || event.sync || 'sr',
    recovered: event.recovered === 'true',
    recorder: event.recorder || null,
    codec: codec as ReplayVideoCodec,
    audioCodec,
    spsHash: event.spsHash || null,
  };
}

/** Field list of a stream entry (`[k1, v1, k2, v2, ...]`) as an object. */
export function eventFields(fields: string[] | null): RecorderEvent {
  const event: RecorderEvent = {};
  for (let i = 0; fields && i + 1 < fields.length; i += 2) {
    event[fields[i]] = fields[i + 1];
  }
  return event;
}
