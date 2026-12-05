import {
  BadRequestException,
  Inject,
  Injectable,
  Logger,
  NotFoundException,
  OnModuleDestroy,
  ServiceUnavailableException,
} from '@nestjs/common';
import { ConfigService } from '@nestjs/config';
import { InjectFlowProducer, InjectQueue } from '@nestjs/bullmq';
import { FlowProducer, Job, Queue, QueueEvents } from 'bullmq';
import { randomUUID } from 'crypto';
import { Dirent, promises as fs } from 'fs';
import * as path from 'path';
import type { Redis } from 'ioredis';
import { EgressSession, ReplayChunk } from '@prisma/client';
import { DatabaseService } from '@/database/database.service';
import { StorageService } from '@/storage/storage.service';
import { REDIS_CLIENT } from '@/redis/redis.constants';
import { getErrorMessage } from '@/common/utils/error.utils';
import {
  REPLAY_CLIP_ENCODE_QUEUE,
  REPLAY_CLIP_FINALIZE_QUEUE,
} from '@/jobs/jobs.constants';
import {
  ReplayClipEncodeJobData,
  ReplayClipFinalizeJobData,
} from '@/jobs/jobs.types';
import {
  ReplayRecordingMode,
  replayChunkSeconds,
  replayRecordingMode,
} from './replay-recording.config';
import {
  PlanChunk,
  RecordingPlan,
  buildRecordingPlan,
  concatList,
  silenceArgs,
  snapshotArgs,
} from './replay-media';
import { probeVideo, runFfmpeg } from './ffmpeg-exec';
import {
  RECORDER_LEASE_ENDED,
  RecorderHeartbeat,
  RecorderSpec,
  recorderKeys,
} from './replay-recorder.util';

/** The longest stretch a snapshot covers: the longest clip (10 minutes). */
export const SNAPSHOT_MAX_SECONDS = 600;
/** How long a snapshot (and the clips cut from it) may be used. */
const SNAPSHOT_TTL_SECONDS = 3600;
/**
 * How long a snapshot's own links to its chunks are kept after its last use
 * (twice its record's lifetime, so a clip queued just before it expires can
 * still be encoded).
 */
const SNAPSHOT_KEEP_MS = 2 * SNAPSHOT_TTL_SECONDS * 1000;
/** A snapshot's files: its concat list (its age) and its preview. */
const SNAPSHOT_PLAN_FILE = 'plan.ffconcat';
const SNAPSHOT_PREVIEW_FILE = 'preview.webm';
/** Chunk rows a snapshot looks at (the window needs at most 600 s / 2 s). */
const SNAPSHOT_MAX_CHUNKS = 300;
/** How long a stop waits for the recorder to let go of the session. */
const STOP_WAIT_MS = 5_000;
/** The open chunk's file while the recorder writes it. */
const PART_SUFFIX = '.part';

export interface ReplaySnapshot {
  snapshotId: string;
  userId: string;
  sessionId: string;
  /** Absolute path of the session's directory */
  sessionDir: string;
  /** Absolute path of the preview .webm */
  path: string;
  plan: RecordingPlan;
  /** The plan's ffconcat list (absolute paths in the snapshot's directory) */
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
}

/**
 * Passthrough replay recording (REPLAY_RECORDING=passthrough): the screen
 * share is recorded as published by the replay recorder (recorder/, a
 * separate service driven through Redis, see replay-recorder.util.ts), and
 * only the clips people make are encoded, by the replay worker.
 *
 * - Recording: the backend adds the share to the recorder's `want` hash and
 *   removes it to stop. The recorder reports finished chunks on its events
 *   stream (ReplayRecorderEventsService), which become ReplayChunk rows.
 * - Preview: a snapshot, the finished chunks plus what the recorder has
 *   written of the open one, stream-copied into one WebM.
 * - Clips: a BullMQ flow; the encode (child) runs in the worker, the finalize
 *   (parent, ReplayClipFinalizeProcessor) in the API.
 */
@Injectable()
export class ReplayPassthroughService implements OnModuleDestroy {
  private readonly logger = new Logger(ReplayPassthroughService.name);
  readonly recordingMode: ReplayRecordingMode;
  private readonly chunkSeconds: number;
  private queueEvents: QueueEvents | null = null;

  constructor(
    private readonly configService: ConfigService,
    private readonly databaseService: DatabaseService,
    private readonly storageService: StorageService,
    @Inject(REDIS_CLIENT) private readonly redis: Redis,
    @InjectQueue(REPLAY_CLIP_ENCODE_QUEUE)
    private readonly encodeQueue: Queue<ReplayClipEncodeJobData>,
    @InjectQueue(REPLAY_CLIP_FINALIZE_QUEUE)
    private readonly finalizeQueue: Queue<ReplayClipFinalizeJobData>,
    @InjectFlowProducer(REPLAY_CLIP_FINALIZE_QUEUE)
    private readonly flowProducer: FlowProducer,
  ) {
    const env = {
      REPLAY_RECORDING: this.configService.get<string>('REPLAY_RECORDING'),
      REPLAY_CHUNK_SECONDS: this.configService.get<string>(
        'REPLAY_CHUNK_SECONDS',
      ),
    };
    this.recordingMode = replayRecordingMode(env);
    this.chunkSeconds = replayChunkSeconds(env);
    if (this.recordingMode === 'passthrough') {
      this.logger.log(
        `Replay recording: passthrough (replay recorder, chunks ${this.chunkSeconds}s)`,
      );
    }
  }

  async onModuleDestroy(): Promise<void> {
    await this.queueEvents?.close();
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
  }): Promise<EgressSession> {
    const { userId, channelId, roomName, videoTrackId, audioTrackId } = params;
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
        recording: 'passthrough',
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
      throw new ServiceUnavailableException(
        "Replays can't be recorded right now: the replay recorder isn't running.",
      );
    }
    if (!beats.some((b) => b.active < b.capacity)) {
      throw new ServiceUnavailableException(
        "Replays can't be recorded right now: the replay recorders are all busy. Try again in a moment.",
      );
    }
  }

  private async heartbeats(): Promise<RecorderHeartbeat[]> {
    const keys: string[] = [];
    let cursor = '0';
    do {
      const [next, batch] = await this.redis.scan(
        cursor,
        'MATCH',
        recorderKeys.nodePattern,
        'COUNT',
        100,
      );
      cursor = next;
      keys.push(...batch);
    } while (cursor !== '0' && keys.length < 1000);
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
   * Snapshot the buffer (its last SNAPSHOT_MAX_SECONDS) into one WebM: the
   * finished chunks and what the recorder has written of the open one.
   */
  async createSnapshot(
    userId: string,
    session: EgressSession,
  ): Promise<ReplaySnapshot> {
    const rows = (
      await this.databaseService.replayChunk.findMany({
        where: { sessionId: session.id },
        orderBy: { seq: 'desc' },
        take: SNAPSHOT_MAX_CHUNKS,
      })
    ).reverse();
    const sessionDir = this.sessionDir(session);
    const snapshotsDir = path.join(sessionDir, 'snapshots');
    await this.storageService.ensureDirectory(snapshotsDir);
    await this.pruneSnapshots(snapshotsDir);
    const snapshotId = randomUUID();
    const dir = path.join(snapshotsDir, snapshotId);
    await this.storageService.ensureDirectory(dir);
    try {
      return await this.buildSnapshot({
        userId,
        session,
        snapshotId,
        dir,
        sessionDir,
        rows,
      });
    } catch (error) {
      await fs.rm(dir, { recursive: true, force: true });
      throw error;
    }
  }

  private async buildSnapshot(params: {
    userId: string;
    session: EgressSession;
    snapshotId: string;
    dir: string;
    sessionDir: string;
    rows: ReplayChunk[];
  }): Promise<ReplaySnapshot> {
    const { userId, session, snapshotId, dir, sessionDir, rows } = params;
    const chunks: PlanChunk[] = [];
    for (const row of rows) {
      const source = path.join(sessionDir, row.filename);
      try {
        // The snapshot keeps its own link to each chunk: the segment cleanup
        // removes chunks from the session directory after
        // REPLAY_SEGMENT_CLEANUP_AGE_MINUTES, and a trim can stay open longer.
        const file = await keepFile(source, dir);
        const durationSeconds =
          row.durationSeconds ?? (await probeVideo(file)).durationSeconds;
        chunks.push({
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
        });
      } catch (error) {
        if ((error as NodeJS.ErrnoException).code !== 'ENOENT') {
          this.logger.warn(
            `Skipping unreadable chunk ${source}: ${getErrorMessage(error)}`,
          );
        }
        // ENOENT: removed by the segment cleanup (older than the buffer)
      }
    }
    const open = await this.openChunk(session, dir, rows.at(-1)?.seq ?? -1);
    if (open) chunks.push(open);
    if (chunks.length === 0) throw warmingUp();

    const plan = buildRecordingPlan(chunks, SNAPSHOT_MAX_SECONDS);
    for (const entry of plan.entries) {
      if (!entry.needsSilence) continue;
      const filled = path.join(dir, `silent-${entry.seq}.webm`);
      await runFfmpeg(silenceArgs(entry.path, entry.durationSeconds, filled), {
        timeoutMs: 60_000,
      });
      entry.path = filled;
    }
    const concat = concatList(plan);
    const concatPath = path.join(dir, SNAPSHOT_PLAN_FILE);
    const output = path.join(dir, SNAPSHOT_PREVIEW_FILE);
    await fs.writeFile(concatPath, concat);
    await runFfmpeg(snapshotArgs(plan, concatPath, output), {
      timeoutMs: 120_000,
    });

    const snapshot: ReplaySnapshot = {
      snapshotId,
      userId,
      sessionId: session.id,
      sessionDir,
      path: output,
      plan,
      concat,
      startWallMs: await this.startWallMs(session, plan),
    };
    await this.redis.set(
      snapshotKey(snapshotId),
      JSON.stringify(snapshot),
      'EX',
      SNAPSHOT_TTL_SECONDS,
    );
    this.logger.log(
      `Snapshot ${snapshotId} of ${session.id}: ${plan.durationSeconds.toFixed(1)}s from ${plan.entries.length} chunks in ${plan.segments} segment(s)${open ? ' (with the open chunk)' : ''}`,
    );
    return snapshot;
  }

  /**
   * What the recorder has written of the chunk it is recording (newer than
   * `afterSeq`), remuxed into `dir` up to its last complete block; null when
   * there is none or it can't be read yet.
   */
  private async openChunk(
    session: EgressSession,
    dir: string,
    afterSeq: number,
  ): Promise<PlanChunk | null> {
    let open: OpenChunk;
    let recorder: string | null;
    try {
      const [raw, lease] = await Promise.all([
        this.redis.get(recorderKeys.open(session.id)),
        this.redis.get(recorderKeys.lease(session.id)),
      ]);
      if (!raw) return null;
      open = JSON.parse(raw) as OpenChunk;
      recorder = lease && lease !== RECORDER_LEASE_ENDED ? lease : null;
    } catch (error) {
      this.logger.debug(
        `No open chunk for ${session.id}: ${getErrorMessage(error)}`,
      );
      return null;
    }
    if (open.seq <= afterSeq || path.basename(open.file) !== open.file) {
      return null;
    }
    const part = path.join(this.sessionDir(session), open.file + PART_SUFFIX);
    const copy = path.join(dir, `open-${open.file}`);
    try {
      await runFfmpeg(
        ['-v', 'error', '-y', '-i', part, '-c', 'copy', '-f', 'webm', copy],
        { timeoutMs: 60_000 },
      );
      const { durationSeconds } = await probeVideo(copy);
      if (!(durationSeconds > 0)) return null;
      return {
        seq: open.seq,
        path: copy,
        startSeconds: open.startSeconds,
        durationSeconds,
        width: open.width,
        height: open.height,
        hasAudio: open.hasAudio,
        sync: open.sync,
        epochSync: open.epochSync,
        recorder,
      };
    } catch (error) {
      // Closed and renamed meanwhile (then reported soon), or nothing
      // readable written yet
      this.logger.debug(
        `Open chunk ${part} not included: ${getErrorMessage(error)}`,
      );
      await fs.rm(copy, { force: true });
      return null;
    }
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

  /** The caller's snapshot, or 404 (unknown, expired, someone else's). */
  async getSnapshot(
    userId: string,
    snapshotId: string,
  ): Promise<ReplaySnapshot> {
    const raw = await this.redis.get(snapshotKey(snapshotId));
    const snapshot = raw ? (JSON.parse(raw) as ReplaySnapshot) : null;
    if (!snapshot || snapshot.userId !== userId) {
      throw new NotFoundException(
        'This replay preview has expired. Open the preview again.',
      );
    }
    return snapshot;
  }

  // ---------------------------------------------------------------------------
  // Clips
  // ---------------------------------------------------------------------------

  /** 503 unless a replay worker is consuming clip encodes. */
  async assertWorkerRunning(): Promise<void> {
    let workers = 0;
    try {
      workers = await this.encodeQueue.getWorkersCount();
    } catch (error) {
      this.logger.warn(
        `Could not count replay workers: ${getErrorMessage(error)}`,
      );
    }
    if (workers === 0) {
      throw new ServiceUnavailableException(
        "Clips can't be made right now: the replay clip worker isn't running.",
      );
    }
  }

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

  /** Queue a clip: the encode in the worker, then the finalize in the API. Returns the job id. */
  async enqueueClip(params: {
    snapshot: ReplaySnapshot;
    range: ClipRange;
    finalize: ReplayClipFinalizeJobData;
  }): Promise<string> {
    const { snapshot, range, finalize } = params;
    const jobId = randomUUID();
    const dir = path.join(snapshot.sessionDir, 'clips');
    await this.storageService.ensureDirectory(dir);
    const encode: ReplayClipEncodeJobData = {
      source: {
        concat: snapshot.concat,
        durationSeconds: snapshot.plan.durationSeconds,
        hasAudio: snapshot.plan.hasAudio,
        width: snapshot.plan.width,
        height: snapshot.plan.height,
      },
      startSeconds: range.startSeconds,
      endSeconds: range.endSeconds,
      outputPath: path.join(dir, `${jobId}.mp4`),
    };
    await this.flowProducer.add({
      name: 'finalize',
      queueName: REPLAY_CLIP_FINALIZE_QUEUE,
      data: finalize,
      opts: {
        jobId,
        attempts: 1,
        removeOnComplete: { age: 3600 },
        removeOnFail: { age: 86400 },
      },
      children: [
        {
          name: 'encode',
          queueName: REPLAY_CLIP_ENCODE_QUEUE,
          data: encode,
          opts: {
            attempts: 2,
            backoff: { type: 'fixed', delay: 2000 },
            removeOnComplete: { age: 3600 },
            removeOnFail: { age: 86400 },
            // A failed encode still runs the finalize, which reports it.
            ignoreDependencyOnFailure: true,
          },
        },
      ],
    });
    await this.redis.expire(
      snapshotKey(snapshot.snapshotId),
      SNAPSHOT_TTL_SECONDS,
    );
    // Restart the snapshot's keep time: its chunk links feed this encode.
    const now = new Date();
    await fs
      .utimes(
        path.join(path.dirname(snapshot.path), SNAPSHOT_PLAN_FILE),
        now,
        now,
      )
      .catch(() => undefined);
    return jobId;
  }

  /** Wait for a queued clip's finalize; resolves with its return value. */
  async waitForClip<T>(jobId: string, timeoutMs: number): Promise<T> {
    this.queueEvents ??= new QueueEvents(REPLAY_CLIP_FINALIZE_QUEUE, {
      connection: this.finalizeQueue.opts.connection,
      prefix: this.finalizeQueue.opts.prefix,
    });
    await this.queueEvents.waitUntilReady();
    const job = await Job.fromId(this.finalizeQueue, jobId);
    if (!job) throw new Error(`clip job ${jobId} not found`);
    return (await job.waitUntilFinished(this.queueEvents, timeoutMs)) as T;
  }

  // ---------------------------------------------------------------------------
  // Helpers
  // ---------------------------------------------------------------------------

  /**
   * Tidy the session's earlier snapshots: their previews go (one share has
   * one preview open at a time), their chunk links stay until
   * SNAPSHOT_KEEP_MS after their last use, for the clips cut from them.
   */
  private async pruneSnapshots(snapshotsDir: string): Promise<void> {
    const entries = await fs
      .readdir(snapshotsDir, { withFileTypes: true })
      .catch((): Dirent[] => []);
    const cutoff = Date.now() - SNAPSHOT_KEEP_MS;
    await Promise.all(
      entries.map(async (entry) => {
        const dir = path.join(snapshotsDir, entry.name);
        if (!entry.isDirectory()) {
          await fs.rm(dir, { force: true });
          return;
        }
        const usedAt = await fs
          .stat(path.join(dir, SNAPSHOT_PLAN_FILE))
          .then((s) => s.mtimeMs)
          .catch(() => 0);
        await (usedAt < cutoff
          ? fs.rm(dir, { recursive: true, force: true })
          : fs.rm(path.join(dir, SNAPSHOT_PREVIEW_FILE), { force: true }));
      }),
    );
  }

  private sessionDir(session: EgressSession): string {
    return this.storageService.resolveSegmentPath(session.segmentPath);
  }
}

/**
 * A hard link to `file` in `dir` (a copy where links aren't supported), so
 * the file outlives its deletion from where it was. Returns the new path.
 */
async function keepFile(file: string, dir: string): Promise<string> {
  const target = path.join(dir, path.basename(file));
  try {
    await fs.link(file, target);
  } catch (error) {
    const code = (error as NodeJS.ErrnoException).code;
    if (code === 'ENOENT') throw error;
    if (code !== 'EEXIST') await fs.copyFile(file, target);
  }
  return target;
}

function warmingUp(): BadRequestException {
  return new BadRequestException(
    'Your replay is still warming up. Keep sharing your screen for a few seconds, then try again.',
  );
}

function snapshotKey(snapshotId: string): string {
  return `replay:snapshot:${snapshotId}`;
}
