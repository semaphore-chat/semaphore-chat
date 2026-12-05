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
