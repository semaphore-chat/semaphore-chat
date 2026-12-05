import { ServerEvents } from '@semaphore-chat/shared';

/**
 * Payload for the `message-fanout` queue. Deliberately minimal — the
 * processor re-reads the message (with spans/author) from the DB rather
 * than trusting a payload snapshot, so it always fans out against the
 * message's current state even if the job sat in the queue for a while.
 */
export interface MessageFanoutJobData {
  messageId: string;
}

/**
 * Payload for the `link-previews` queue. `room`/`event` are carried through
 * because they describe *where* to broadcast the re-processed message, not
 * its content — the processor re-reads spans from the DB for the same
 * always-current-state reason as message-fanout.
 */
export interface LinkPreviewJobData {
  messageId: string;
  room: string;
  // Only ever UPDATE_MESSAGE (re-processed message always broadcasts as an
  // update) — narrowed from ServerEvents so LinkPreviewsService's payload
  // type-checks against UpdateMessagePayload specifically.
  event: typeof ServerEvents.UPDATE_MESSAGE;
}

/**
 * Payload for the `timeout-expiry` queue, a delayed job that fires when a
 * community timeout ends. The processor re-reads the timeout and recomputes
 * the user's voice grants from current state, so an extended, re-applied or
 * lifted timeout needs no payload update. `expiresAt` (ISO) is informational.
 */
export interface TimeoutExpiryJobData {
  userId: string;
  communityId: string;
  expiresAt: string;
  /**
   * The moderator who applied the timeout, carried for the TIMEOUT_REMOVED
   * event the job sends when the timeout ends by itself. Optional only for
   * jobs queued before it was added; the processor falls back to the row.
   */
  moderatorId?: string;
}

/** Payload for the `replay-rollover` queue: roll session's video over from chunk `seq`. */
export interface ReplayRolloverJobData {
  sessionId: string;
  seq: number;
}

/** One audio chunk's span (livekit/replay-media.ts). */
export interface AudioPart {
  path: string;
  inSeconds: number;
  outSeconds: number | null;
}

/**
 * What a passthrough clip is cut from: the recording plan (see
 * livekit/replay-media.ts) as plain JSON, written to disk by the worker.
 */
export interface ReplayClipSource {
  concat: string;
  durationSeconds: number;
  startWallMs: number;
  audioOffsetSeconds: number | null;
  audioParts: AudioPart[] | null;
  width: number;
  height: number;
}

/** Payload for the `replay-clip-encode` queue (replay worker). */
export interface ReplayClipEncodeJobData {
  source: ReplayClipSource;
  startSeconds: number;
  endSeconds: number;
  /** Absolute path the worker writes the MP4 to (on the replay volume) */
  outputPath: string;
}

/** Result of a `replay-clip-encode` job. */
export interface ReplayClipEncodeResult {
  outputPath: string;
}

/** Payload for the `replay-clip-finalize` queue (API), the encode's parent. */
export interface ReplayClipFinalizeJobData {
  userId: string;
  sessionId: string;
  channelId: string;
  /** 'library' | 'dm' | 'channel' as in CaptureReplayDto, or 'download' for replay/stream */
  destination: 'library' | 'dm' | 'channel' | 'download';
  targetChannelId?: string;
  targetDirectMessageGroupId?: string;
  requestedDurationSeconds: number;
  estimatedDurationSeconds: number;
}
