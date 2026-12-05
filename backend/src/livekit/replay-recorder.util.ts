/**
 * The backend's side of the replay recorder's Redis contract (see
 * recorder/README.md) and how the recorder shows up in LiveKit rooms.
 */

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
}

/**
 * Parse a `chunk` event; null when it is malformed. The file name must be a
 * plain `.webm` name, so it can only point inside the session's directory.
 */
export function parseChunkEvent(event: RecorderEvent): RecorderChunk | null {
  const seq = Number(event.seq);
  const startSeconds = Number(event.startSeconds);
  const durationSeconds =
    event.durationSeconds !== undefined ? Number(event.durationSeconds) : null;
  const width = Number(event.width);
  const height = Number(event.height);
  const file = event.file ?? '';
  if (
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
    !file.endsWith('.webm')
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
