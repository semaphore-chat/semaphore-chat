import {
  BadRequestException,
  HttpException,
  HttpStatus,
  Inject,
  Injectable,
  Logger,
  NotFoundException,
  OnModuleDestroy,
  ServiceUnavailableException,
} from '@nestjs/common';
import { ConfigService } from '@nestjs/config';
import { Cron } from '@nestjs/schedule';
import { InjectQueue } from '@nestjs/bullmq';
import { Job, Queue, QueueEvents } from 'bullmq';
import { randomUUID } from 'crypto';
import {
  createReadStream,
  createWriteStream,
  Dirent,
  promises as fs,
} from 'fs';
import * as path from 'path';
import { pipeline } from 'stream/promises';
import type { Redis } from 'ioredis';
import { EgressSession } from '@prisma/client';
import { DatabaseService } from '@/database/database.service';
import { StorageService } from '@/storage/storage.service';
import { REDIS_CLIENT } from '@/redis/redis.constants';
import { getErrorMessage } from '@/common/utils/error.utils';
import { ProcessSlots } from '@/common/utils/process-slots.util';
import { REPLAY_CLIP_QUEUE } from '@/jobs/jobs.constants';
import {
  ReplayClipCopyInput,
  ReplayClipCopyJobData,
  ReplayClipCopyResult,
  ReplayClipFinalizeJobData,
} from '@/jobs/jobs.types';
import { replayChunkSeconds } from './replay-recording.config';
import {
  PlanChunk,
  RecordingPlan,
  SNAPSHOT_PREVIEW,
  buildRecordingPlan,
  clipCopyArgs,
  concatList,
  silenceArgs,
} from './replay-media';
import { runFfmpeg } from './ffmpeg-exec';
import {
  ChunkIndex,
  chunkDurationSeconds,
  chunkIndexPath,
  openChunkDurationSeconds,
  readChunkIndex,
  readChunkIndexes,
} from './replay-chunk-index';
import { buildVirtualMp4 } from './replay-virtual-mp4';
import {
  RECORDER_EVENTS_GROUP,
  RECORDER_LEASE_ENDED,
  RecorderChunk,
  RecorderHeartbeat,
  RecorderSpec,
  assertH264Codec,
  eventFields,
  knownVideoCodec,
  parseChunkEvent,
  recorderKeys,
  videoCodecOf,
} from './replay-recorder.util';

/** The longest stretch a snapshot covers: the longest clip (10 minutes). */
export const SNAPSHOT_MAX_SECONDS = 600;
/** How long a snapshot (and the clips cut from it) may be used. */
const SNAPSHOT_TTL_SECONDS = 3600;
/**
 * Snapshots and clip copies work in `<REPLAY_SEGMENTS_PATH>/_replay-work`,
 * outside the session directories, so ending a share (which deletes its
 * directory) doesn't pull files from under a queued or running clip:
 * - `snapshots/<session>/<snapshot>/`: links to the chunks (copies where the
 *   storage has no hard links) and, for a preview, its MP4 head and layout;
 * - `clips/<job>.mp4`: the copy's output, moved away by the finalize (and,
 *   while it is made, its concat list and silent fills).
 * The orphan sweep (ReplaySegmentsService) leaves this directory alone;
 * sweepWork tidies it.
 */
export const REPLAY_WORK_DIR = '_replay-work';
/**
 * A snapshot nobody can ask for (no record: never published, its record
 * expired, or a removal that stopped half-way) goes after this long unused,
 * longer than one takes to build; so do all the snapshots of an ended
 * session.
 */
const SNAPSHOT_IDLE_MS = 5 * 60 * 1000;
/**
 * A queued clip's reference lasts this long: its job waits in Redis, whoever
 * runs it.
 */
const CLIP_REF_MAX_AGE_MS = 24 * 3600 * 1000;
/** How often what is in use (a build, a request, a clip's run) is marked. */
const IN_USE_REFRESH_MS = 30_000;
/** A clip output the finalize never picked up goes after this long. */
const CLIP_OUTPUT_MAX_AGE_MS = 24 * 3600 * 1000;
/**
 * A snapshot's files: its last use (mtime; marked while it is built), its
 * preview's head and layout (mtime: when it was made), and its references.
 * One per queued clip cut from it, and a live one per download copying it,
 * request reading it or run of a clip job: marked while that goes on, and
 * stale SNAPSHOT_IDLE_MS after it stopped.
 */
const SNAPSHOT_USED_FILE = '.used';
const CLIP_REF_PREFIX = 'ref-';
const LIVE_REF_PREFIX = `${CLIP_REF_PREFIX}live-`;
/**
 * Written to read the time of the file system the marks are on, so ages
 * don't depend on the clocks of the instances.
 */
const CLOCK_FILE = '.clock';
/** Recorder events not yet consumed that a snapshot looks at, at most. */
const UNCONSUMED_SCAN_MAX = 1000;
/** How long a request that gave up on a clip keeps the finalize from posting it. */
const CLIP_OUTCOME_TTL_SECONDS = 24 * 3600;
/** How long a request waits once the finalize has its clip (it is nearly done). */
const CLIP_LATE_WAIT_MS = 2 * 60 * 1000;
/**
 * One preview snapshot per user at a time, held with a short lock, renewed
 * while it is made: one whose process died doesn't block the next for long.
 */
const SNAPSHOT_LOCK_MS = 8_000;
const SNAPSHOT_LOCK_RENEW_MS = 2_500;
/** How long a preview waits for the user's other one. */
const SNAPSHOT_LOCK_WAIT_MS = 10_000;
/** A read gives a preview's record its full life again when less is left. */
const SNAPSHOT_RENEW_SECONDS = 1800;
/** Reads stop doing that this long after the snapshot was made. */
const SNAPSHOT_MAX_AGE_MS = 3 * 3600 * 1000;
/** Reads tidy a session's snapshots at most this often. */
const READ_TIDY_INTERVAL_MS = 30_000;
/**
 * The record's `path`. No such file is ever written: a replica from before an
 * upgrade, which sends the file at `path`, answers 404.
 */
const SNAPSHOT_NO_FILE = 'no-single-file';
/** Clip entries this close to the range get their silence filled in too. */
const SILENCE_MARGIN_SECONDS = 1;
/**
 * One user's start holds the others back with a short lock, renewed while it
 * runs. They wait longer than the lock lasts, so a start whose process died
 * doesn't refuse the next one.
 */
const START_LOCK_MS = 10_000;
const START_LOCK_RENEW_MS = 3_000;
const START_LOCK_WAIT_MS = 15_000;
const RECORDER_NOT_RUNNING =
  "Replays can't be recorded right now: the replay recorder isn't running.";
/** Previews of a session that stay when nothing else needs the older ones. */
const PREVIEWS_KEPT = 2;
/** Lock that keeps the work-directory sweep to one replica. */
const WORK_SWEEP_LOCK_KEY = 'replay:work-sweep-lock';
/** Chunk rows a snapshot looks at (the window needs at most 600 s / 2 s). */
const SNAPSHOT_MAX_CHUNKS = 300;
/** How long a stop waits for the recorder to let go of the session. */
const STOP_WAIT_MS = 5_000;
/** The open chunk's file while the recorder writes it. */
const PART_SUFFIX = '.part';
/** An H.264 clip's stream copy: seconds even for a 10-minute clip */
const COPY_TIMEOUT_MS = 120_000;
/**
 * H.264 downloads (replay/stream) copy inline in the request: at most this
 * many at once per API process, and a request that can't start within
 * COPY_SLOT_WAIT_MS fails rather than queueing on.
 */
const COPY_DOWNLOAD_SLOTS = 2;
const COPY_SLOT_WAIT_MS = 60_000;

export interface ReplaySnapshot {
  snapshotId: string;
  userId: string;
  sessionId: string;
  /** Absolute path of the snapshot's directory (outside the session's) */
  dir: string;
  /** A file that never exists (see SNAPSHOT_NO_FILE) */
  path: string;
  /** When it was made, in ms since the epoch */
  createdAt: number;
  /** Length of the preview; absent when the snapshot has none */
  previewSize?: number;
  plan: RecordingPlan;
  /** The plan's ffconcat list, without silent fills (see copyClip) */
  concat: string;
  /** Wall-clock time of the snapshot's 0, in ms since the epoch */
  startWallMs: number;
}

export interface ClipRange {
  startSeconds: number;
  endSeconds: number;
}

/** The recorder's `open:<session>` record (recorder/internal/control). */
interface OpenChunk {
  seq: number;
  file: string;
  startSeconds: number;
  width: number;
  height: number;
  hasAudio: boolean;
  sync: string;
  epochSync: string;
  /** Absent: a record from before H.264 (VP8) */
  codec?: string;
  spsHash?: string;
  /** The lease holder when it was read (not part of the record) */
  recorder?: string | null;
}

/**
 * Passthrough replay recording: the screen share is recorded as published by
 * the replay recorder (recorder/, a separate service driven through Redis,
 * see replay-recorder.util.ts), and a clip is the chunks stream-copied into
 * an MP4: no transcode anywhere.
 *
 * - Recording: the backend adds the share to the recorder's `want` hash and
 *   removes it to stop. The recorder reports finished chunks on its events
 *   stream (ReplayRecorderEventsService), which become ReplayChunk rows.
 * - Preview: a snapshot, the finished chunks plus what the recorder has
 *   indexed of the open one, behind an MP4 index that points into them
 *   (replay-virtual-mp4.ts): no media is copied.
 * - Clips: the chunks are stream-copied into an MP4 in the API, in a
 *   `replay-clip` job (ReplayClipCopyProcessor) that then finalizes it, or
 *   inline for a download.
 */
@Injectable()
export class ReplayPassthroughService implements OnModuleDestroy {
  private readonly logger = new Logger(ReplayPassthroughService.name);
  private readonly chunkSeconds: number;
  private readonly queueEvents = new Map<string, QueueEvents>();
  private warnedCopies = false;
  /** When a read last tidied each session's snapshots (by their directory) */
  private readonly readTidies = new Map<string, number>();
  private readonly copySlots = new ProcessSlots(
    COPY_DOWNLOAD_SLOTS,
    COPY_SLOT_WAIT_MS,
  );

  constructor(
    private readonly configService: ConfigService,
    private readonly databaseService: DatabaseService,
    private readonly storageService: StorageService,
    @Inject(REDIS_CLIENT) private readonly redis: Redis,
    @InjectQueue(REPLAY_CLIP_QUEUE)
    private readonly clipQueue: Queue<ReplayClipCopyJobData>,
  ) {
    this.chunkSeconds = replayChunkSeconds({
      REPLAY_CHUNK_SECONDS: this.configService.get<string>(
        'REPLAY_CHUNK_SECONDS',
      ),
    });
    this.logger.log(
      `Replay recording: replay recorder, chunks ${this.chunkSeconds}s`,
    );
  }

  async onModuleDestroy(): Promise<void> {
    await Promise.all([...this.queueEvents.values()].map((e) => e.close()));
  }

  // ---------------------------------------------------------------------------
  // Recording
  // ---------------------------------------------------------------------------

  /**
   * Start recording a share: create the session row, then ask the recorder
   * for it. 503 when no recorder is running or all are full.
   */
  async start(params: {
    userId: string;
    channelId: string;
    roomName: string;
    videoTrackId: string;
    audioTrackId?: string;
    /** The published track's codec (its MIME type or codec name; empty: not known yet) */
    videoCodec?: string;
  }): Promise<EgressSession> {
    const { userId, channelId, roomName, videoTrackId, audioTrackId } = params;
    // The codec may still be unknown here (empty; it arrives with the first
    // chunk); a listed codec that isn't H.264 is refused.
    assertH264Codec(params.videoCodec);
    await this.assertRecorderAvailable();
    const sessionId = randomUUID();
    const session = await this.databaseService.egressSession.create({
      data: {
        id: sessionId,
        // No egress: a stable placeholder (the column is unique)
        egressId: `recorder-${sessionId}`,
        userId,
        roomName,
        channelId,
        segmentPath: sessionId,
        // null when the track's codec isn't known yet: the first chunk's
        videoCodec: knownVideoCodec(params.videoCodec),
        status: 'active',
        startedAt: new Date(),
      },
    });
    const spec: RecorderSpec = {
      sessionId,
      room: roomName,
      participantIdentity: userId,
      videoTrackSid: videoTrackId,
      ...(audioTrackId ? { audioTrackSid: audioTrackId } : {}),
      dir: session.segmentPath,
      chunkSeconds: this.chunkSeconds,
    };
    try {
      await this.redis.hset(recorderKeys.want, sessionId, JSON.stringify(spec));
      await this.redis.publish(recorderKeys.changed, sessionId);
    } catch (error) {
      await this.databaseService.egressSession
        .delete({ where: { id: sessionId } })
        .catch(() => undefined);
      throw error;
    }
    this.logger.log(`Passthrough recording ${sessionId} requested`);
    return session;
  }

  /**
   * Stop recording a session: remove it from `want`, then wait (briefly) for
   * its recorder to let go, so the caller can delete its directory without
   * racing the last chunk's write.
   */
  async stopRecording(sessionId: string): Promise<void> {
    try {
      await this.unwant(sessionId);
    } catch (error) {
      this.logger.warn(
        `Could not remove recording ${sessionId} from the recorder: ${getErrorMessage(error)}`,
      );
      return;
    }
    const deadline = Date.now() + STOP_WAIT_MS;
    while (Date.now() < deadline) {
      const lease = await this.redis
        .get(recorderKeys.lease(sessionId))
        .catch(() => null);
      if (lease === null || lease === RECORDER_LEASE_ENDED) return;
      await new Promise((resolve) => setTimeout(resolve, 100));
    }
    this.logger.warn(
      `Recorder still held ${sessionId} ${STOP_WAIT_MS} ms after the stop`,
    );
  }

  /** Remove a session from the recorder's `want` hash. */
  async unwant(sessionId: string): Promise<void> {
    if ((await this.redis.hdel(recorderKeys.want, sessionId)) > 0) {
      await this.redis.publish(recorderKeys.changed, sessionId);
    }
  }

  /** Session ids in the recorder's `want` hash. */
  async wantedSessions(): Promise<string[]> {
    return this.redis.hkeys(recorderKeys.want);
  }

  /** Whether the share of a session ended by itself (the recorder's tombstone lease). */
  async shareEnded(sessionId: string): Promise<boolean> {
    return (
      (await this.redis.get(recorderKeys.lease(sessionId))) ===
      RECORDER_LEASE_ENDED
    );
  }

  /**
   * 503 unless a recorder has sent a heartbeat recently (they expire after
   * 15 s) and has room for another recording.
   */
  async assertRecorderAvailable(): Promise<void> {
    let beats: RecorderHeartbeat[] = [];
    try {
      beats = await this.heartbeats();
    } catch (error) {
      this.logger.warn(
        `Could not read replay recorder heartbeats: ${getErrorMessage(error)}`,
      );
    }
    if (beats.length === 0) {
      throw new ServiceUnavailableException(RECORDER_NOT_RUNNING);
    }
    if (!beats.some((b) => b.active < b.capacity)) {
      throw new ServiceUnavailableException(
        "Replays can't be recorded right now: the replay recorders are all busy. Try again in a moment.",
      );
    }
  }

  /** Keys matching a pattern (SCAN, at most 1000). */
  private async scanKeys(pattern: string): Promise<string[]> {
    const keys: string[] = [];
    let cursor = '0';
    do {
      const [next, batch] = await this.redis.scan(
        cursor,
        'MATCH',
        pattern,
        'COUNT',
        100,
      );
      cursor = next;
      keys.push(...batch);
    } while (cursor !== '0' && keys.length < 1000);
    return keys;
  }

  private async heartbeats(): Promise<RecorderHeartbeat[]> {
    const keys = await this.scanKeys(recorderKeys.nodePattern);
    if (keys.length === 0) return [];
    const values = await this.redis.mget(...keys);
    const beats: RecorderHeartbeat[] = [];
    for (const value of values) {
      if (!value) continue; // expired between the scan and the read
      try {
        const beat = JSON.parse(value) as Partial<RecorderHeartbeat>;
        if (
          typeof beat.active === 'number' &&
          typeof beat.capacity === 'number'
        ) {
          beats.push({ active: beat.active, capacity: beat.capacity });
        }
      } catch {
        // Not a heartbeat
      }
    }
    return beats;
  }

  /** Buffer length so far (session info): finished chunks plus the open one. */
  async bufferedSeconds(sessionId: string): Promise<{
    seconds: number;
    chunks: number;
    startedAt: Date | null;
  }> {
    const chunks = await this.databaseService.replayChunk.findMany({
      where: { sessionId },
      orderBy: { seq: 'asc' },
      select: { durationSeconds: true, createdAt: true },
    });
    if (chunks.length === 0) return { seconds: 0, chunks: 0, startedAt: null };
    const finished = chunks.reduce((t, c) => t + (c.durationSeconds ?? 0), 0);
    // The open chunk: about the time since the last one was reported
    const open = Math.min(
      this.chunkSeconds,
      Math.max(
        0,
        (Date.now() - chunks[chunks.length - 1].createdAt.getTime()) / 1000,
      ),
    );
    const seconds = Math.min(finished + open, SNAPSHOT_MAX_SECONDS);
    return {
      seconds,
      chunks: chunks.length,
      startedAt: new Date(Date.now() - seconds * 1000),
    };
  }

  // ---------------------------------------------------------------------------
  // Snapshot (preview)
  // ---------------------------------------------------------------------------

  /**
   * Snapshot the buffer (its last SNAPSHOT_MAX_SECONDS): the finished chunks
   * and what the recorder has indexed of the open one, and, for a preview,
   * the MP4 head and layout that play them as one file.
   */
  async createSnapshot(
    userId: string,
    session: EgressSession,
    { preview = true }: { preview?: boolean } = {},
  ): Promise<ReplaySnapshot> {
    const snapshotsDir = this.snapshotsDir(session.id);
    const snapshotId = randomUUID();
    const dir = path.join(snapshotsDir, snapshotId);
    await this.storageService.ensureDirectory(dir);
    const used = path.join(dir, SNAPSHOT_USED_FILE);
    let stopMarking: (() => void) | undefined;
    const steps = stepTimer();
    try {
      // In use from here until it is made: the prune leaves it alone
      await fs.writeFile(used, '');
      stopMarking = keepMarked(used);
      await this.tidySnapshots(snapshotsDir);
      // The open chunk first: the recorder reports a chunk before it moves
      // the open record on, so every chunk before the open one is reported
      // (in the stream, or consumed into a row) by the time it is read.
      const open = await this.readOpenChunk(session.id);
      const unconsumed = await this.unconsumedChunks(session.id);
      const rows = await this.databaseService.replayChunk.findMany({
        where: { sessionId: session.id },
        orderBy: { seq: 'desc' },
        take: SNAPSHOT_MAX_CHUNKS,
      });
      steps.add('state');
      return await this.buildSnapshot({
        userId,
        session,
        snapshotId,
        dir,
        chunks: mergeChunks(
          rows.map((row) => ({ ...row, codec: videoCodecOf(row.codec) })),
          unconsumed,
        ),
        open,
        preview,
        steps,
      });
    } catch (error) {
      await fs.rm(dir, { recursive: true, force: true });
      throw error;
    } finally {
      stopMarking?.();
    }
  }

  /**
   * Run `make` (a recording's start) after any other start of the same user
   * is done, on any replica: two at once would leave two recordings.
   */
  async withStartLock<T>(userId: string, make: () => Promise<T>): Promise<T> {
    const key = `replay:start-lock:${userId}`;
    const token = randomUUID();
    const deadline = Date.now() + START_LOCK_WAIT_MS;
    const take = async () => {
      try {
        return await this.redis.set(key, token, 'PX', START_LOCK_MS, 'NX');
      } catch (error) {
        this.logger.warn(
          `Could not take the replay start lock: ${getErrorMessage(error)}`,
        );
        throw new ServiceUnavailableException(RECORDER_NOT_RUNNING);
      }
    };
    while ((await take()) !== 'OK') {
      if (Date.now() >= deadline) {
        throw new HttpException(
          'A replay is already being started. Wait for it to finish.',
          HttpStatus.TOO_MANY_REQUESTS,
        );
      }
      await new Promise((resolve) => setTimeout(resolve, 100));
    }
    const renewal = this.renewLock(
      key,
      token,
      START_LOCK_MS,
      START_LOCK_RENEW_MS,
    );
    try {
      return await make();
    } finally {
      clearInterval(renewal);
      await this.releaseLock(key, token);
    }
  }

  /** Keep a lock that is still ours, until the returned timer is cleared. */
  private renewLock(
    key: string,
    token: string,
    leaseMs: number,
    everyMs: number,
  ): ReturnType<typeof setInterval> {
    return setInterval(() => {
      this.redis
        .eval(
          "if redis.call('GET', KEYS[1]) == ARGV[1] then return redis.call('PEXPIRE', KEYS[1], ARGV[2]) end return 0",
          1,
          key,
          token,
          leaseMs,
        )
        .catch((error: unknown) =>
          this.logger.warn(`Could not renew ${key}: ${getErrorMessage(error)}`),
        );
    }, everyMs);
  }

  /** Delete a lock only if it is still ours (it may have expired and been taken). */
  private async releaseLock(key: string, token: string): Promise<void> {
    await this.redis
      .eval(
        "if redis.call('GET', KEYS[1]) == ARGV[1] then return redis.call('DEL', KEYS[1]) end return 0",
        1,
        key,
        token,
      )
      .catch(() => undefined);
  }

  /**
   * Run `make` (a preview snapshot) after any other one of the same user is
   * done; 429 if that takes more than SNAPSHOT_LOCK_WAIT_MS.
   */
  async withSnapshotLock<T>(
    userId: string,
    make: () => Promise<T>,
  ): Promise<T> {
    const key = `replay:snapshot-lock:${userId}`;
    const token = randomUUID();
    const deadline = Date.now() + SNAPSHOT_LOCK_WAIT_MS;
    while (
      (await this.redis.set(key, token, 'PX', SNAPSHOT_LOCK_MS, 'NX')) !== 'OK'
    ) {
      if (Date.now() >= deadline) {
        throw new HttpException(
          'A replay preview is already being made. Wait for it to finish.',
          HttpStatus.TOO_MANY_REQUESTS,
        );
      }
      await new Promise((resolve) => setTimeout(resolve, 100));
    }
    const renewal = this.renewLock(
      key,
      token,
      SNAPSHOT_LOCK_MS,
      SNAPSHOT_LOCK_RENEW_MS,
    );
    try {
      return await make();
    } finally {
      clearInterval(renewal);
      await this.releaseLock(key, token);
    }
  }

  private async buildSnapshot(params: {
    userId: string;
    session: EgressSession;
    snapshotId: string;
    dir: string;
    chunks: RecorderChunk[];
    open: OpenChunk | null;
    preview: boolean;
    steps: StepTimer;
  }): Promise<ReplaySnapshot> {
    const { userId, session, snapshotId, dir, steps } = params;
    // Replay is H.264 only. The newest chunk decides, not the codec LiveKit
    // listed at start (which may have been unknown then).
    const codec = params.open
      ? videoCodecOf(params.open.codec)
      : (params.chunks.at(-1)?.codec ??
        (session.videoCodec ? videoCodecOf(session.videoCodec) : undefined));
    if (codec) assertH264Codec(codec);
    const open = await this.openChunk(
      session,
      dir,
      params.open,
      params.chunks.at(-1)?.seq ?? -1,
      // A capture wants the newest seconds; a preview goes by the index
      !params.preview,
    );
    steps.add('open chunk');
    const finished = await this.finishedChunks(
      session,
      dir,
      params.chunks.filter((row) => row.codec === codec),
      SNAPSHOT_MAX_SECONDS - (open?.chunk.durationSeconds ?? 0),
      steps,
    );
    const chunks = open ? [...finished, open] : finished;
    if (chunks.length === 0) throw warmingUp();

    const plan = buildRecordingPlan(
      chunks.map((c) => c.chunk),
      SNAPSHOT_MAX_SECONDS,
    );
    const indexes = new Map(chunks.map((c) => [c.chunk.seq, c.index]));
    const planIndexes = plan.entries.map((entry) => indexes.get(entry.seq)!);
    const output = path.join(dir, SNAPSHOT_PREVIEW.head);
    let previewSize: number | undefined;
    // The head is only for watching: a clip or a download reads the chunks
    // by the plan
    if (params.preview) {
      const mp4 = buildVirtualMp4(plan, planIndexes);
      steps.add('mp4');
      await fs.writeFile(output, mp4.head);
      await fs.writeFile(
        path.join(dir, SNAPSHOT_PREVIEW.layout),
        JSON.stringify(mp4.layout),
      );
      previewSize = mp4.size;
      steps.add('write');
    }

    const snapshot: ReplaySnapshot = {
      snapshotId,
      userId,
      sessionId: session.id,
      dir,
      path: path.join(dir, SNAPSHOT_NO_FILE),
      createdAt: Date.now(),
      previewSize,
      plan,
      concat: concatList(plan),
      startWallMs: await this.startWallMs(session, plan),
    };
    // Its last use is now, from the moment it can be asked for
    await mark(path.join(dir, SNAPSHOT_USED_FILE));
    await this.redis.set(
      snapshotKey(snapshotId),
      JSON.stringify(snapshot),
      'EX',
      SNAPSHOT_TTL_SECONDS,
    );
    if (params.preview) await this.tidySnapshots(path.dirname(dir), dir);
    steps.add('publish');
    const walked = planIndexes.filter((index) => index.walked).length;
    const copied = chunks.filter((c) => c.copied).length;
    this.logger.log(
      `Snapshot ${snapshotId} of ${session.id} (${codec}): ${plan.durationSeconds.toFixed(1)}s from ${plan.entries.length} chunks in ${plan.segments} segment(s)${open ? ' (with the open chunk)' : ''}; ${walked} walked; ${copied ? `${copied} copied` : 'linked'}; ${steps.summary()}`,
    );
    return snapshot;
  }

  /**
   * The newest finished chunks covering `seconds`, linked into `dir`, with
   * their indexes, oldest first. One that can't be read is left out, so the
   * preview and the clips agree on the times.
   */
  private async finishedChunks(
    session: EgressSession,
    dir: string,
    rows: RecorderChunk[],
    seconds: number,
    steps: StepTimer,
  ): Promise<SnapshotChunk[]> {
    const sessionDir = this.sessionDir(session);
    const found: SnapshotChunk[] = [];
    let total = 0;
    let next = rows.length;
    while (next > 0 && total < seconds) {
      // As many as the reported lengths say are still needed
      let from = next;
      for (let expected = total; from > 0 && expected < seconds;) {
        expected += rows[--from].durationSeconds ?? this.chunkSeconds;
      }
      const kept: {
        row: RecorderChunk;
        source: string;
        file: string;
        copied: boolean;
      }[] = [];
      for (const row of rows.slice(from, next)) {
        const source = path.join(sessionDir, row.filename);
        try {
          if (path.basename(row.filename) !== row.filename) {
            throw new Error('not a chunk file name');
          }
          // The snapshot keeps its own link to each chunk: the session's end
          // removes its directory, and a trim or a queued clip can outlast it.
          kept.push({ row, source, ...(await this.keepFile(source, dir)) });
        } catch (error) {
          // ENOENT: removed by the segment cleanup (older than the buffer)
          if ((error as NodeJS.ErrnoException).code !== 'ENOENT') {
            this.logger.warn(
              `Skipping unreadable chunk ${source}: ${getErrorMessage(error)}`,
            );
          }
        }
      }
      steps.add('link');
      const indexes = await readChunkIndexes(
        kept.map(({ file, source }) => ({
          file,
          indexPath: chunkIndexPath(source),
        })),
      );
      const batch: SnapshotChunk[] = [];
      for (const [i, result] of indexes.entries()) {
        const { row, source, file, copied } = kept[i];
        if (result.status === 'rejected') {
          this.logger.warn(
            `Skipping unreadable chunk ${source}: ${getErrorMessage(result.reason)}`,
          );
          await fs.rm(file, { force: true });
          continue;
        }
        const index = result.value;
        const durationSeconds =
          row.durationSeconds ?? chunkDurationSeconds(index);
        batch.push({
          index,
          copied,
          chunk: {
            seq: row.seq,
            path: file,
            startSeconds: row.startSeconds,
            durationSeconds,
            recovered: row.recovered,
            width: row.width,
            height: row.height,
            hasAudio: row.hasAudio,
            sync: row.sync,
            epochSync: row.epochSync,
            recorder: row.recorder,
          },
        });
        total += Math.max(0, durationSeconds);
      }
      steps.add('index');
      found.unshift(...batch);
      next = from;
    }
    // A length of 0 is left out of the plan, and so of the indexes
    return found.filter((c) => c.chunk.durationSeconds > 0);
  }

  /**
   * A hard link to `file` in `dir`, so the file outlives its deletion from
   * where it was. Where the storage has no links, a copy (of its first
   * `length()` bytes, when given): as slow as the file is big.
   */
  private async keepFile(
    file: string,
    dir: string,
    length?: () => Promise<number>,
  ): Promise<{ file: string; copied: boolean }> {
    const target = path.join(dir, path.basename(file));
    try {
      await fs.link(file, target);
    } catch (error) {
      const code = (error as NodeJS.ErrnoException).code;
      if (code === 'ENOENT') throw error;
      if (code !== 'EEXIST') {
        if (!this.warnedCopies) {
          this.warnedCopies = true;
          this.logger.warn(
            `The replay folder's storage refused a hard link (${code}): snapshots copy their chunks, which makes them slow`,
          );
        }
        if (length) {
          const end = (await length()) - 1;
          await pipeline(
            createReadStream(file, { start: 0, end }),
            createWriteStream(target),
          );
        } else {
          await fs.copyFile(file, target);
        }
        return { file: target, copied: true };
      }
    }
    return { file: target, copied: false };
  }

  /** The recorder's open chunk record and its lease holder; null when none. */
  private async readOpenChunk(sessionId: string): Promise<OpenChunk | null> {
    try {
      const [raw, lease] = await Promise.all([
        this.redis.get(recorderKeys.open(sessionId)),
        this.redis.get(recorderKeys.lease(sessionId)),
      ]);
      if (!raw) return null;
      const open = JSON.parse(raw) as OpenChunk;
      open.recorder = lease && lease !== RECORDER_LEASE_ENDED ? lease : null;
      return open;
    } catch (error) {
      this.logger.debug(
        `No open chunk for ${sessionId}: ${getErrorMessage(error)}`,
      );
      return null;
    }
  }

  /**
   * Chunks of a session the recorder has reported that the events consumer
   * hasn't stored yet: entries pending in the consumer group (read, not yet
   * acknowledged: a replica died, or the database is down) and entries not
   * delivered yet. Normally none; a snapshot without them would miss a
   * chunk's worth of the share.
   */
  private async unconsumedChunks(sessionId: string): Promise<RecorderChunk[]> {
    const events = recorderKeys.events;
    const entries: [string, string[]][] = [];
    try {
      const groups = (await this.redis.xinfo('GROUPS', events)) as unknown[][];
      const group = groups
        .map(fieldMap)
        .find((g) => g.name === RECORDER_EVENTS_GROUP);
      if (!group) {
        // The consumer hasn't started: everything is unconsumed
        entries.push(
          ...((await this.redis.xrevrange(
            events,
            '+',
            '-',
            'COUNT',
            UNCONSUMED_SCAN_MAX,
          )) as [string, string[]][]),
        );
      } else {
        const pending = (await this.redis.xpending(
          events,
          RECORDER_EVENTS_GROUP,
          '-',
          '+',
          UNCONSUMED_SCAN_MAX,
        )) as [string, ...unknown[]][];
        for (const [id] of pending) {
          entries.push(
            ...((await this.redis.xrange(events, id, id)) as [
              string,
              string[],
            ][]),
          );
        }
        entries.push(
          ...((await this.redis.xrange(
            events,
            `(${String(group['last-delivered-id'])}`,
            '+',
            'COUNT',
            UNCONSUMED_SCAN_MAX,
          )) as [string, string[]][]),
        );
      }
    } catch (error) {
      // No stream yet, or Redis trouble: the rows alone
      this.logger.debug(
        `Could not read unconsumed recorder events: ${getErrorMessage(error)}`,
      );
      return [];
    }
    const chunks: RecorderChunk[] = [];
    for (const [, fields] of entries) {
      const event = eventFields(fields);
      if (event.type !== 'chunk' || event.sessionId !== sessionId) continue;
      const chunk = parseChunkEvent(event);
      if (chunk) chunks.push(chunk);
    }
    return chunks;
  }

  /**
   * What the recorder has indexed of the chunk it is recording (newer than
   * `afterSeq`), linked into `dir`; null when there is none or it can't be
   * read yet.
   */
  private async openChunk(
    session: EgressSession,
    dir: string,
    open: OpenChunk | null,
    afterSeq: number,
    tail: boolean,
  ): Promise<SnapshotChunk | null> {
    if (
      !open ||
      open.seq <= afterSeq ||
      path.basename(open.file) !== open.file ||
      videoCodecOf(open.codec) !== 'h264'
    ) {
      return null;
    }
    const final = path.join(this.sessionDir(session), open.file);
    const indexPath = chunkIndexPath(final);
    // Gone as `.part`: just closed, and renamed
    for (const stillOpen of [true, false]) {
      const source = stillOpen ? final + PART_SUFFIX : final;
      const options = { open: stillOpen, tail, indexPath };
      try {
        const { file, copied } = await this.keepFile(
          source,
          dir,
          stillOpen
            ? async () => (await readChunkIndex(source, options)).size
            : undefined,
        );
        const index = await readChunkIndex(file, options);
        return {
          index,
          copied,
          chunk: {
            seq: open.seq,
            path: file,
            startSeconds: open.startSeconds,
            durationSeconds: openChunkDurationSeconds(index),
            width: open.width,
            height: open.height,
            hasAudio: open.hasAudio,
            sync: open.sync,
            epochSync: open.epochSync,
            recorder: open.recorder ?? null,
          },
        };
      } catch (error) {
        await fs.rm(path.join(dir, path.basename(source)), { force: true });
        if (stillOpen && (error as NodeJS.ErrnoException).code === 'ENOENT') {
          continue;
        }
        // Nothing indexed yet, or gone
        this.logger.debug(
          `Open chunk ${source} not included: ${getErrorMessage(error)}`,
        );
        break;
      }
    }
    return null;
  }

  /**
   * Wall time of a plan's 0: the session's epoch (`epoch:<session>`, unix ns)
   * plus the plan's start on the session timeline; when either is unknown,
   * now minus the plan's length.
   */
  private async startWallMs(
    session: EgressSession,
    plan: RecordingPlan,
  ): Promise<number> {
    const fallback = Date.now() - plan.durationSeconds * 1000;
    if (plan.startSeconds === null) return fallback;
    try {
      const raw = await this.redis.get(recorderKeys.epoch(session.id));
      const ns = raw ? Number(raw.split(' ')[0]) : NaN;
      if (!Number.isFinite(ns) || ns <= 0) return fallback;
      return Math.round(ns / 1e6 + plan.startSeconds * 1000);
    } catch {
      return fallback;
    }
  }

  /** Remove a snapshot nobody was given (a download's), unless a clip holds it. */
  async discardSnapshot(snapshot: ReplaySnapshot): Promise<void> {
    await this.removeSnapshot(snapshot.dir);
  }

  /** The time now by the clock of the work directory's file system. */
  private async fileSystemNow(): Promise<number> {
    await this.storageService.ensureDirectory(this.workPath());
    const file = this.workPath(CLOCK_FILE);
    await fs.writeFile(file, '.');
    return (await fs.stat(file)).mtimeMs;
  }

  /**
   * Remove a snapshot's record and directory, unless a reference holds it.
   * A hold writes its reference, then checks the record (holdSnapshot); here
   * the record goes, then the references are read again. So whoever comes at
   * the same moment is either seen here or finds no record.
   */
  private async removeSnapshot(dir: string): Promise<void> {
    try {
      if (await this.isHeld(dir)) return;
      await this.redis.del(snapshotKey(path.basename(dir)));
      if (await this.isHeld(dir)) return;
      await fs.rm(dir, { recursive: true, force: true });
    } catch (error) {
      // The sweep gets it later
      this.logger.warn(
        `Could not remove snapshot ${path.basename(dir)}: ${getErrorMessage(error)}`,
      );
    }
  }

  private async isHeld(dir: string): Promise<boolean> {
    const files = await fs
      .readdir(dir)
      .catch((error: NodeJS.ErrnoException) => {
        if (error.code === 'ENOENT') return [] as string[];
        throw error;
      });
    const refs = files.filter((f) => f.startsWith(CLIP_REF_PREFIX));
    if (refs.length === 0) return false;
    const now = await this.fileSystemNow();
    const held = await Promise.all(
      refs.map(async (ref) => {
        const at = await mtimeMs(path.join(dir, ref));
        const maxAge = ref.startsWith(LIVE_REF_PREFIX)
          ? SNAPSHOT_IDLE_MS
          : CLIP_REF_MAX_AGE_MS;
        return at !== null && now - at < maxAge;
      }),
    );
    return held.includes(true);
  }

  /**
   * Keep a snapshot's files while `id` (a clip, a download or a read) needs
   * them; returns the reference to delete afterwards. 404 when the snapshot
   * is gone: `stillThere` looks its record up (see removeSnapshot).
   */
  private async holdSnapshot(
    snapshot: ReplaySnapshot,
    id: string,
    stillThere: (key: string) => Promise<number>,
  ): Promise<string> {
    const ref = path.join(snapshot.dir, `${CLIP_REF_PREFIX}${id}`);
    try {
      await fs.writeFile(ref, '');
    } catch (error) {
      if ((error as NodeJS.ErrnoException).code !== 'ENOENT') throw error;
      throw previewExpired();
    }
    try {
      if ((await stillThere(snapshotKey(snapshot.snapshotId))) !== 1) {
        throw previewExpired();
      }
    } catch (error) {
      await fs.rm(ref, { force: true });
      throw error;
    }
    return ref;
  }

  /**
   * holdSnapshot for work this process is doing now (a download, a read):
   * returns what ends the hold. Should the process die, the hold goes stale
   * by itself.
   */
  private async holdWhileRunning(
    snapshot: ReplaySnapshot,
  ): Promise<() => Promise<void>> {
    const ref = await this.holdSnapshot(
      snapshot,
      `live-${randomUUID()}`,
      (key) => this.redis.exists(key),
    );
    return endOfHold(ref);
  }

  /** The caller's snapshot, or 404 (unknown, expired, someone else's, removed). */
  async getSnapshot(
    userId: string,
    snapshotId: string,
  ): Promise<ReplaySnapshot> {
    const raw = await this.redis.get(snapshotKey(snapshotId));
    const snapshot = raw ? (JSON.parse(raw) as ReplaySnapshot) : null;
    if (!snapshot || snapshot.userId !== userId || !snapshot.dir) {
      throw previewExpired();
    }
    // Its last use
    try {
      await mark(path.join(snapshot.dir, SNAPSHOT_USED_FILE));
    } catch (error) {
      // Not found here (a shared volume can lag): the record stays until it
      // expires
      if ((error as NodeJS.ErrnoException).code === 'ENOENT') {
        throw previewExpired();
      }
    }
    return snapshot;
  }

  /**
   * The caller's snapshot, held until `release` so that its preview isn't
   * removed while it is being sent.
   */
  async readSnapshot(
    userId: string,
    snapshotId: string,
  ): Promise<{ snapshot: ReplaySnapshot; release: () => Promise<void> }> {
    const snapshot = await this.getSnapshot(userId, snapshotId);
    const end = await this.holdWhileRunning(snapshot);
    try {
      // A long watch doesn't expire half-way
      const key = snapshotKey(snapshotId);
      if (
        Date.now() - snapshot.createdAt < SNAPSHOT_MAX_AGE_MS &&
        (await this.redis.ttl(key)) < SNAPSHOT_RENEW_SECONDS
      ) {
        await this.redis.expire(key, SNAPSHOT_TTL_SECONDS);
      }
    } catch (error) {
      await end();
      throw error;
    }
    return {
      snapshot,
      release: async () => {
        await end();
        await this.tidyAfterRead(path.dirname(snapshot.dir));
      },
    };
  }

  /** tidySnapshots, not for every range a player asks for. */
  private async tidyAfterRead(snapshotsDir: string): Promise<void> {
    const now = Date.now();
    const due = now - READ_TIDY_INTERVAL_MS;
    if ((this.readTidies.get(snapshotsDir) ?? 0) > due) return;
    for (const [dir, at] of this.readTidies) {
      if (at <= due) this.readTidies.delete(dir);
    }
    this.readTidies.set(snapshotsDir, now);
    await this.tidySnapshots(snapshotsDir);
  }

  // ---------------------------------------------------------------------------
  // Clips
  // ---------------------------------------------------------------------------

  /**
   * The range a capture request asks for, in seconds of the snapshot:
   * a custom range (clamped to the snapshot) or the last N minutes.
   */
  resolveRange(
    snapshot: ReplaySnapshot,
    request: {
      startSeconds?: number;
      endSeconds?: number;
      durationMinutes?: number;
    },
  ): ClipRange {
    const length = snapshot.plan.durationSeconds;
    if (
      request.startSeconds !== undefined &&
      request.endSeconds !== undefined
    ) {
      if (request.startSeconds >= request.endSeconds) {
        throw new BadRequestException('Start time must be before end time');
      }
      if (request.startSeconds >= length) {
        throw new BadRequestException(
          'That part of the replay is no longer available. Try a more recent time range.',
        );
      }
      return {
        startSeconds: request.startSeconds,
        endSeconds: Math.min(request.endSeconds, length),
      };
    }
    const wanted = (request.durationMinutes || 1) * 60;
    return { startSeconds: Math.max(0, length - wanted), endSeconds: length };
  }

  /** A clip's source and output (the copy's job data). */
  private clipJob(
    snapshot: ReplaySnapshot,
    range: ClipRange,
    outputPath: string,
  ): ReplayClipCopyInput {
    return {
      source: {
        concat: snapshot.concat,
        entries: snapshot.plan.entries,
        durationSeconds: snapshot.plan.durationSeconds,
        hasAudio: snapshot.plan.hasAudio,
        width: snapshot.plan.width,
        height: snapshot.plan.height,
      },
      startSeconds: range.startSeconds,
      endSeconds: range.endSeconds,
      outputPath,
    };
  }

  /**
   * Queue a clip and return its job id: the copy and the finalize in one
   * `replay-clip` job in the API.
   */
  async enqueueClip(params: {
    snapshot: ReplaySnapshot;
    range: ClipRange;
    finalize: ReplayClipFinalizeJobData;
  }): Promise<string> {
    const { snapshot, range } = params;
    const jobId = randomUUID();
    const dir = this.workPath('clips');
    await this.storageService.ensureDirectory(dir);
    // The clip's hold on the snapshot's files, until its finalize ran. It
    // also gives the record its full life again.
    const ref = await this.holdSnapshot(snapshot, jobId, (key) =>
      this.redis.expire(key, SNAPSHOT_TTL_SECONDS),
    );
    const finalize: ReplayClipFinalizeJobData = {
      ...params.finalize,
      snapshotDir: snapshot.dir,
    };
    const copy = this.clipJob(snapshot, range, path.join(dir, `${jobId}.mp4`));
    try {
      await this.clipQueue.add(
        'clip',
        { copy, finalize },
        {
          jobId,
          attempts: 1,
          removeOnComplete: { age: 3600 },
          removeOnFail: { age: 86400 },
        },
      );
    } catch (error) {
      await fs.rm(ref, { force: true });
      throw error;
    }
    return jobId;
  }

  /**
   * A clip, stream-copied from the chunks into `outputPath` (MP4; see
   * clipCopyArgs). Used by the `replay-clip` job and inline downloads.
   */
  async copyClip(
    data: ReplayClipCopyInput,
    clipId: string,
  ): Promise<ReplayClipCopyResult> {
    const { source, startSeconds, endSeconds, outputPath } = data;
    const concatPath = `${outputPath}.ffconcat`;
    const temporary = [concatPath];
    const started = Date.now();
    // The job may run on another replica than the one that queued it. On a
    // shared NFS volume that replica's client can still cache the work folder
    // as missing; creating it here asks the server and clears that.
    await this.storageService.ensureDirectory(path.dirname(outputPath));
    try {
      // A job queued before an upgrade has only its list
      const concat = source.entries
        ? concatList({
            entries: await this.withSilence(data, temporary),
          } as RecordingPlan)
        : source.concat;
      await fs.writeFile(concatPath, concat);
      await runFfmpeg(
        clipCopyArgs({
          plan: source,
          concatPath,
          startSeconds,
          endSeconds,
          outputPath,
        }),
        { timeoutMs: COPY_TIMEOUT_MS },
      );
    } catch (error) {
      await fs.rm(outputPath, { force: true });
      throw error;
    } finally {
      for (const file of temporary) await fs.rm(file, { force: true });
    }
    this.logger.log(
      `Copied clip ${clipId} (${(endSeconds - startSeconds).toFixed(1)}s, no encode) in ${((Date.now() - started) / 1000).toFixed(1)}s`,
    );
    return { outputPath };
  }

  /**
   * A clip's plan entries, with a silent track made for those without audio
   * that it reads: the ones in its range, and the first of the list, which
   * gives FFmpeg its streams. The fills are named after the clip.
   */
  private async withSilence(
    { source, startSeconds, endSeconds, outputPath }: ReplayClipCopyInput,
    temporary: string[],
  ): Promise<RecordingPlan['entries']> {
    const entries: RecordingPlan['entries'] = [];
    let at = 0;
    for (const [i, entry] of source.entries!.entries()) {
      const read =
        i === 0 ||
        (at < endSeconds + SILENCE_MARGIN_SECONDS &&
          at + entry.durationSeconds > startSeconds - SILENCE_MARGIN_SECONDS);
      at += entry.durationSeconds;
      // (A snapshot from before an upgrade names its fills already)
      if (
        !read ||
        !entry.needsSilence ||
        path.basename(entry.path).startsWith('silent-')
      ) {
        entries.push(entry);
        continue;
      }
      const filled = `${outputPath}.silent-${entry.seq}.mkv`;
      temporary.push(filled);
      await runFfmpeg(silenceArgs(entry.path, entry.durationSeconds, filled), {
        timeoutMs: 60_000,
      });
      entries.push({ ...entry, path: filled });
    }
    return entries;
  }

  /**
   * A download of an H.264 recording (replay/stream): copied now, in the
   * request, in one of this process's copy slots. Returns the MP4's path
   * (the caller deletes it).
   */
  async copyClipNow(
    snapshot: ReplaySnapshot,
    range: ClipRange,
  ): Promise<string> {
    const id = randomUUID();
    const dir = this.workPath('clips');
    await this.storageService.ensureDirectory(dir);
    // Hold the snapshot's files while copying, like a queued clip
    const end = await this.holdWhileRunning(snapshot);
    try {
      const { outputPath } = await this.copySlots.run(() =>
        this.copyClip(
          this.clipJob(snapshot, range, path.join(dir, `${id}.mp4`)),
          id,
        ),
      );
      return outputPath;
    } finally {
      await end();
    }
  }

  /**
   * A clip job's run holds the snapshot itself, beside the job's reference:
   * a stalled job can run again while its first run is still copying, and
   * the run that ends first removes the job's reference. Returns what ends
   * the run's hold.
   */
  async holdClipRun(
    data: ReplayClipFinalizeJobData,
  ): Promise<() => Promise<void>> {
    const dir = this.snapshotDirOf(data);
    const nothing = () => Promise.resolve();
    if (!dir) return nothing;
    const ref = path.join(dir, `${LIVE_REF_PREFIX}${randomUUID()}`);
    try {
      await fs.writeFile(ref, '');
    } catch (error) {
      // The copy says what is wrong, if anything is
      this.logger.warn(
        `Could not hold snapshot ${path.basename(dir)}: ${getErrorMessage(error)}`,
      );
      return nothing;
    }
    return endOfHold(ref);
  }

  private snapshotDirOf(data: ReplayClipFinalizeJobData): string | undefined {
    if (!data.snapshotDir) return undefined;
    const dir = path.resolve(data.snapshotDir);
    return dir.startsWith(this.workPath('snapshots') + path.sep)
      ? dir
      : undefined;
  }

  /**
   * A clip's finalize is over (posted, failed or discarded): drop its hold on
   * the snapshot, and remove what nothing needs any more.
   */
  async releaseClip(
    jobId: string,
    data: ReplayClipFinalizeJobData,
  ): Promise<void> {
    const dir = this.snapshotDirOf(data);
    if (!dir) return;
    await fs
      .rm(path.join(dir, `${CLIP_REF_PREFIX}${jobId}`), { force: true })
      .catch(() => undefined);
    // Made for this clip alone: nobody was given it
    if (await fileExists(path.join(dir, SNAPSHOT_PREVIEW.head))) {
      await this.tidySnapshots(path.dirname(dir));
    } else {
      await this.removeSnapshot(dir);
    }
  }

  /**
   * The finalize's claim on a clip's outcome: false when the request
   * waiting for it gave up (waitForClip timed out and told its caller the
   * clip failed), in which case the clip must be discarded, not posted.
   */
  async claimClipOutcome(jobId: string): Promise<boolean> {
    const key = clipOutcomeKey(jobId);
    const set = await this.redis.set(
      key,
      'finalize',
      'EX',
      CLIP_OUTCOME_TTL_SECONDS,
      'NX',
    );
    return set === 'OK' || (await this.redis.get(key)) === 'finalize';
  }

  /** The events of a queue, opened on first use. */
  private async eventsOf(queue: Queue): Promise<QueueEvents> {
    let events = this.queueEvents.get(queue.name);
    if (!events) {
      events = new QueueEvents(queue.name, {
        connection: queue.opts.connection,
        prefix: queue.opts.prefix,
      });
      this.queueEvents.set(queue.name, events);
    }
    await events.waitUntilReady();
    return events;
  }

  /** Wait for a queued `replay-clip` job; resolves with its return value. */
  async waitForClip<T>(jobId: string, timeoutMs: number): Promise<T> {
    const job = await Job.fromId(this.clipQueue, jobId);
    if (!job) throw new Error(`clip job ${jobId} not found`);
    const queueEvents = await this.eventsOf(this.clipQueue);
    try {
      return (await job.waitUntilFinished(queueEvents, timeoutMs)) as T;
    } catch (error) {
      if (await job.isFailed().catch(() => false)) throw error;
      // Timed out. Give the clip up unless its finalize already has it, so
      // a clip the caller is told failed is never posted later (and a retry
      // doesn't post it twice).
      const gaveUp = await this.redis.set(
        clipOutcomeKey(jobId),
        'abandoned',
        'EX',
        CLIP_OUTCOME_TTL_SECONDS,
        'NX',
      );
      if (gaveUp === 'OK') {
        throw new ClipAbandonedError(
          'it took too long, so it was cancelled (nothing was saved or posted)',
        );
      }
      return (await job.waitUntilFinished(queueEvents, CLIP_LATE_WAIT_MS)) as T;
    }
  }

  // ---------------------------------------------------------------------------
  // Helpers
  // ---------------------------------------------------------------------------

  /** pruneSnapshots of a running share, when a failure mustn't fail the caller. */
  private async tidySnapshots(
    snapshotsDir: string,
    current?: string,
  ): Promise<void> {
    await this.pruneSnapshots(snapshotsDir, true, current).catch((error) =>
      this.logger.warn(
        `Could not tidy the snapshots in ${snapshotsDir}: ${getErrorMessage(error)}`,
      ),
    );
  }

  /**
   * Tidy a session's snapshots. Those a clip, a download or a read holds
   * (`ref-<id>` files) stay. Of the rest:
   * - published previews (preview and record both there): PREVIEWS_KEPT
   *   stay while the share runs, the newest made (`current`, when just
   *   made) and then the last used; the others go at once, and all of them
   *   SNAPSHOT_IDLE_MS unused once the share is over;
   * - anything else (being built, or left behind) goes after
   *   SNAPSHOT_IDLE_MS unused.
   */
  private async pruneSnapshots(
    snapshotsDir: string,
    sessionActive: boolean,
    current?: string,
  ): Promise<void> {
    const entries = await fs
      .readdir(snapshotsDir, { withFileTypes: true })
      .catch((): Dirent[] => []);
    if (entries.length === 0) return;
    const now = await this.fileSystemNow();
    const infos = (
      await Promise.all(
        entries.map(async (entry) => {
          const dir = path.join(snapshotsDir, entry.name);
          if (!entry.isDirectory()) {
            await fs.rm(dir, { force: true });
            return null;
          }
          const files = await fs.readdir(dir).catch(() => null);
          if (!files) return null;
          const published =
            files.includes(SNAPSHOT_PREVIEW.head) &&
            (await this.redis.exists(snapshotKey(entry.name))) === 1;
          // After the record: publishing marks the use first. Never 0: a
          // snapshot whose marker isn't written yet is brand new
          const madeAt =
            (await mtimeMs(path.join(dir, SNAPSHOT_PREVIEW.layout))) ?? 0;
          const usedAt =
            (await mtimeMs(path.join(dir, SNAPSHOT_USED_FILE))) ??
            (await mtimeMs(dir)) ??
            now;
          return { dir, usedAt, madeAt, published };
        }),
      )
    ).filter((info) => info !== null);
    const previews = infos.filter((info) => info.published);
    const made = (info: (typeof infos)[number]) =>
      info.dir === current ? Infinity : info.madeAt;
    // The one just made may not have been asked for yet: it stays, however
    // recently others were used
    const newest = [...previews].sort((a, b) => made(b) - made(a)).slice(0, 1);
    const kept = new Set([
      ...newest,
      ...previews
        .filter((info) => !newest.includes(info))
        .sort((a, b) => b.usedAt - a.usedAt)
        .slice(0, PREVIEWS_KEPT - newest.length),
    ]);
    await Promise.all(
      infos.map(async (info) => {
        const idle = now - info.usedAt > SNAPSHOT_IDLE_MS;
        const remove = info.published
          ? !kept.has(info) || (!sessionActive && idle)
          : idle;
        if (remove) await this.removeSnapshot(info.dir);
      }),
    );
  }

  /**
   * Tidy the work directory (one replica every 5 minutes): the snapshots
   * of every session (those of ended sessions go once no clip needs them)
   * and clip outputs no finalize picked up.
   */
  @Cron('*/5 * * * *')
  async sweepWork(): Promise<void> {
    try {
      const locked = await this.redis.set(
        WORK_SWEEP_LOCK_KEY,
        String(process.pid),
        'PX',
        4 * 60 * 1000,
        'NX',
      );
      if (locked !== 'OK') return;
      const active = new Set(
        (
          await this.databaseService.egressSession.findMany({
            where: { status: 'active' },
            select: { id: true },
          })
        ).map((s) => s.id),
      );
      const root = this.workPath('snapshots');
      const sessions = await fs.readdir(root).catch((): string[] => []);
      for (const sessionId of sessions) {
        const dir = path.join(root, sessionId);
        await this.pruneSnapshots(dir, active.has(sessionId));
        // Only when empty
        await fs.rmdir(dir).catch(() => undefined);
      }
      const clips = this.workPath('clips');
      const cutoff = Date.now() - CLIP_OUTPUT_MAX_AGE_MS;
      for (const name of await fs.readdir(clips).catch((): string[] => [])) {
        const file = path.join(clips, name);
        const at = await mtimeMs(file);
        if (at !== null && at < cutoff) await fs.rm(file, { force: true });
      }
    } catch (error) {
      this.logger.warn(
        `Replay work directory sweep failed: ${getErrorMessage(error)}`,
      );
    }
  }

  private workPath(...parts: string[]): string {
    return this.storageService.resolveSegmentPath(
      path.join(REPLAY_WORK_DIR, ...parts),
    );
  }

  private snapshotsDir(sessionId: string): string {
    return this.workPath('snapshots', sessionId);
  }

  private sessionDir(session: EgressSession): string {
    return this.storageService.resolveSegmentPath(session.segmentPath);
  }
}

/** A chunk a snapshot covers: its plan entry's source and its index. */
interface SnapshotChunk {
  chunk: PlanChunk;
  index: ChunkIndex;
  /** Copied: the storage had no hard link */
  copied: boolean;
}

/** The time each step of a snapshot took, for its log line. */
function stepTimer() {
  const taken = new Map<string, number>();
  let last = performance.now();
  return {
    add(step: string) {
      const now = performance.now();
      taken.set(step, (taken.get(step) ?? 0) + now - last);
      last = now;
    },
    summary: () =>
      [...taken].map(([step, ms]) => `${step} ${Math.round(ms)}ms`).join(', '),
  };
}
type StepTimer = ReturnType<typeof stepTimer>;

function warmingUp(): BadRequestException {
  return new BadRequestException(
    'Your replay is still warming up. Keep sharing your screen for a few seconds, then try again.',
  );
}

function previewExpired(): NotFoundException {
  return new NotFoundException(
    'This replay preview has expired. Open the preview again.',
  );
}

/**
 * Set a file's mtime to now, by writing to it: the file system's clock, not
 * this instance's. ENOENT for a missing file, which isn't made again.
 */
async function mark(file: string): Promise<void> {
  const handle = await fs.open(file, 'r+');
  try {
    await handle.write('.', 0);
  } finally {
    await handle.close();
  }
}

/** Mark `file` as in use every IN_USE_REFRESH_MS until the returned stop. */
function keepMarked(file: string): () => void {
  const timer = setInterval(() => {
    mark(file).catch(() => undefined);
  }, IN_USE_REFRESH_MS);
  return () => clearInterval(timer);
}

/** Keep a live reference marked; returns what removes it. */
function endOfHold(ref: string): () => Promise<void> {
  const stopMarking = keepMarked(ref);
  return async () => {
    stopMarking();
    await fs.rm(ref, { force: true }).catch(() => undefined);
  };
}

async function fileExists(file: string): Promise<boolean> {
  return (await mtimeMs(file)) !== null;
}

function snapshotKey(snapshotId: string): string {
  return `replay:snapshot:${snapshotId}`;
}

function clipOutcomeKey(jobId: string): string {
  return `replay:clip-outcome:${jobId}`;
}

/** A synchronous clip request gave up waiting; the clip was cancelled. */
export class ClipAbandonedError extends Error {}

async function mtimeMs(file: string): Promise<number | null> {
  return fs
    .stat(file)
    .then((s) => s.mtimeMs)
    .catch(() => null);
}

/**
 * The chunks a snapshot covers: the stored rows (newest first, as read)
 * plus reported chunks not stored yet, by seq, oldest first, at most
 * SNAPSHOT_MAX_CHUNKS.
 */
function mergeChunks(
  rows: RecorderChunk[],
  unconsumed: RecorderChunk[],
): RecorderChunk[] {
  const bySeq = new Map<number, RecorderChunk>();
  for (const chunk of [...rows, ...unconsumed]) {
    // A stored row wins (the first report of a seq)
    if (!bySeq.has(chunk.seq)) bySeq.set(chunk.seq, chunk);
  }
  return [...bySeq.values()]
    .sort((a, b) => a.seq - b.seq)
    .slice(-SNAPSHOT_MAX_CHUNKS);
}

/** XINFO's `[k1, v1, k2, v2, ...]` reply as an object. */
function fieldMap(raw: unknown[]): Record<string, unknown> {
  const out: Record<string, unknown> = {};
  for (let i = 0; i + 1 < raw.length; i += 2) out[String(raw[i])] = raw[i + 1];
  return out;
}
