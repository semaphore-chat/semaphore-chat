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

/**
 * What a passthrough clip is cut from: the snapshot's chunk list (see
 * livekit/replay-media.ts), written to disk by the worker.
 */
export interface ReplayClipSource {
  /** ffconcat list of the chunks (absolute paths on the replay volume) */
  concat: string;
  durationSeconds: number;
  hasAudio: boolean;
  /** Size the clip is encoded at (the largest picture of the chunks) */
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

/**
 * Payload for the `replay-clip` queue (API): an H.264 clip, copied from the
 * chunks (`copy`, as an encode job's data), then finalized like an encoded one.
 */
export interface ReplayClipCopyJobData {
  copy: ReplayClipEncodeJobData;
  finalize: ReplayClipFinalizeJobData;
}

/** Result of a `replay-clip-encode` job. */
export interface ReplayClipEncodeResult {
  outputPath: string;
  /**
   * The worker's configured encoder (absent from workers before it was
   * added); with `fallback`, libx264 made the clip instead
   */
  encoder?: string;
  /** True when the hardware encoder failed and libx264 made it */
  fallback?: boolean;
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
  /** The snapshot the clip is cut from; the finalize drops the clip's hold on it */
  snapshotDir?: string;
}
