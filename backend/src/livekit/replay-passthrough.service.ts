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
import {
  DirectFileOutput,
  EgressClient,
  EgressInfo,
  EgressStatus,
} from 'livekit-server-sdk';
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
  REPLAY_ROLLOVER_QUEUE,
  replayRolloverJobId,
} from '@/jobs/jobs.constants';
import {
  ReplayClipEncodeJobData,
  ReplayClipFinalizeJobData,
  ReplayRolloverJobData,
} from '@/jobs/jobs.types';
import { EGRESS_CLIENT } from './providers/egress-client.provider';
import {
  ReplayRecordingMode,
  replayAvOffsetMs,
  replayChunkSeconds,
  replayRecordingMode,
} from './replay-recording.config';
import {
  PlanChunk,
  RecordingPlan,
  buildRecordingPlan,
  findAudioJoin,
  findJoin,
  snapshotArgs,
  wallJoinSeconds,
} from './replay-media';
import { decodePcm, probePackets, probeVideo, runFfmpeg } from './ffmpeg-exec';

/** The longest stretch a snapshot covers: the longest clip (10 minutes). */
export const SNAPSHOT_MAX_SECONDS = 600;
/** How long a snapshot (and the clips cut from it) may be used. */
const SNAPSHOT_TTL_SECONDS = 3600;
const EGRESS_WAIT_MS = 15_000;
/**
 * On egress v1.8 a video TrackEgress often (about 9 starts in 20, measured
 * with scripts/replay-proof/startrate.sh) never starts writing: its pipeline
 * waits for a keyframe that doesn't come. A new egress is a new subscriber,
 * which gets a keyframe, so the first chunk is retried (a failed rollover
 * keeps the current chunk recording and is retried too). Egress v1.14 had
 * none in 20.
 */
const FIRST_CHUNK_ATTEMPTS = 5;
/** How long a new video chunk may take to record (a failed rollover is retried). */
const START_WAIT_MS = 5_000;
const LOCK_TTL_MS = 45_000;
/**
 * How long a snapshot's own links to its chunks are kept after its last use
 * (twice its record's lifetime, so a clip queued just before it expires can
 * still be encoded).
 */
const SNAPSHOT_KEEP_MS = 2 * SNAPSHOT_TTL_SECONDS * 1000;
/** A snapshot's files: its concat list (its age) and its preview. */
const SNAPSHOT_PLAN_FILE = 'plan.ffconcat';
const SNAPSHOT_PREVIEW_FILE = 'preview.webm';
/** Video packets after a chunk's first that must match too. */
const JOIN_CONFIRM = 3;
/** How far into the overlap an audio splice goes (see setAudioJoins). */
const AUDIO_SPLICE_LEAD_SECONDS = 0.1;
/** How far a matched splice may be from the wall-time estimate. */
const JOIN_MAX_OFFSET_SECONDS = 0.5;

export interface ReplaySnapshot {
  snapshotId: string;
  userId: string;
  sessionId: string;
  /** Absolute path of the session's directory */
  sessionDir: string;
  /** Absolute path of the preview .webm */
  path: string;
  plan: RecordingPlan;
  width: number;
  height: number;
}

export interface ClipRange {
  startSeconds: number;
  endSeconds: number;
}

/**
 * Passthrough replay recording (REPLAY_RECORDING=passthrough): the screen
 * share is recorded as published, with TrackEgress (no transcode), and only
 * the clips people make are encoded, by the replay worker.
 *
 * - Video: one TrackEgress .webm at a time. Every REPLAY_CHUNK_SECONDS a
 *   rollover starts the next chunk, waits until it records, then stops the
 *   previous one (neighbours overlap; each chunk starts on a keyframe because
 *   a new subscriber gets one). The session's `egressId` always names the
 *   current video chunk, so the composite code paths (stop, egress_ended,
 *   reconcile, stale-session heal) keep working on it.
 * - Audio: one TrackEgress .ogg for the whole share.
 * - Preview: a snapshot, the buffer stream-copied into one WebM.
 * - Clips: a BullMQ flow; the encode (child) runs in the worker, the finalize
 *   (parent, ReplayClipFinalizeProcessor) in the API.
 */
@Injectable()
export class ReplayPassthroughService implements OnModuleDestroy {
  private readonly logger = new Logger(ReplayPassthroughService.name);
  readonly recordingMode: ReplayRecordingMode;
  private readonly avOffsetMs: number;
  private readonly chunkSeconds: number;
  private readonly egressOutputPath: string;
  private queueEvents: QueueEvents | null = null;
  /** findJoin results by "<egress id>><egress id>" (finished chunks don't change) */
  private readonly joins = new Map<string, number | null>();

  constructor(
    @Inject(EGRESS_CLIENT)
    private readonly egressClient: EgressClient,
    private readonly configService: ConfigService,
    private readonly databaseService: DatabaseService,
    private readonly storageService: StorageService,
    @Inject(REDIS_CLIENT) private readonly redis: Redis,
    @InjectQueue(REPLAY_ROLLOVER_QUEUE)
    private readonly rolloverQueue: Queue<ReplayRolloverJobData>,
    @InjectQueue(REPLAY_CLIP_ENCODE_QUEUE)
    private readonly encodeQueue: Queue<ReplayClipEncodeJobData>,
    @InjectQueue(REPLAY_CLIP_FINALIZE_QUEUE)
    private readonly finalizeQueue: Queue<ReplayClipFinalizeJobData>,
    @InjectFlowProducer(REPLAY_CLIP_FINALIZE_QUEUE)
    private readonly flowProducer: FlowProducer,
  ) {
    const env = {
      REPLAY_RECORDING: this.configService.get<string>('REPLAY_RECORDING'),
      REPLAY_AV_OFFSET_MS: this.configService.get<string>(
        'REPLAY_AV_OFFSET_MS',
      ),
      REPLAY_CHUNK_SECONDS: this.configService.get<string>(
        'REPLAY_CHUNK_SECONDS',
      ),
    };
    this.recordingMode = replayRecordingMode(env);
    this.avOffsetMs = replayAvOffsetMs(env);
    this.chunkSeconds = replayChunkSeconds(env);
    this.egressOutputPath =
      this.configService.get<string>('REPLAY_EGRESS_OUTPUT_PATH') || '/out';
    if (this.recordingMode === 'passthrough') {
      this.logger.log(
        `Replay recording: passthrough (chunks ${this.chunkSeconds}s, A/V offset ${this.avOffsetMs}ms)`,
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
   * Start recording a share: the first audio chunk (if any) and the first video chunk. Creates
   * the session row once the video records; on failure stops whatever started.
   */
  async start(params: {
    userId: string;
    channelId: string;
    roomName: string;
    videoTrackId: string;
    audioTrackId?: string;
  }): Promise<EgressSession> {
    const { userId, channelId, roomName, videoTrackId, audioTrackId } = params;
    const sessionId = randomUUID();
    const started: string[] = [];
    try {
      let audio: EgressInfo | null = null;
      if (audioTrackId) {
        audio = await this.startTrack(
          roomName,
          sessionId,
          audioChunkFilename(0),
          audioTrackId,
        );
        started.push(audio.egressId);
      }
      let video: EgressInfo | null = null;
      let videoActive: EgressInfo | null = null;
      let seq = 0;
      for (; seq < FIRST_CHUNK_ATTEMPTS && !videoActive; seq++) {
        video = await this.startTrack(
          roomName,
          sessionId,
          chunkFilename(seq),
          videoTrackId,
        );
        started.push(video.egressId);
        videoActive = await this.waitForStatus(
          video.egressId,
          'active',
          START_WAIT_MS,
        );
        if (!videoActive) {
          this.logger.warn(
            `Video egress ${video.egressId} did not start recording (attempt ${seq + 1} of ${FIRST_CHUNK_ATTEMPTS})`,
          );
          await this.stopEgressQuietly(video.egressId);
        }
      }
      if (!video || !videoActive) throw new Error('video egress did not start');
      const videoSeq = seq - 1;
      const audioActive = audio
        ? await this.waitForStatus(audio.egressId, 'active')
        : null;
      if (audio && !audioActive) {
        this.logger.warn(
          `Audio egress ${audio.egressId} did not start; recording video only`,
        );
      }

      const session = await this.databaseService.egressSession.create({
        data: {
          egressId: video.egressId,
          userId,
          roomName,
          channelId,
          segmentPath: sessionId,
          recording: 'passthrough',
          status: 'active',
          startedAt: new Date(),
          chunks: {
            create: [
              {
                kind: 'video',
                seq: videoSeq,
                egressId: video.egressId,
                trackId: videoTrackId,
                filename: chunkFilename(videoSeq),
                status: 'active',
                startedAtNs: videoActive.startedAt,
              },
              ...(audio && audioActive && audioTrackId
                ? [
                    {
                      kind: 'audio',
                      seq: 0,
                      egressId: audio.egressId,
                      trackId: audioTrackId,
                      filename: audioChunkFilename(0),
                      status: 'active',
                      startedAtNs: audioActive.startedAt,
                    },
                  ]
                : []),
            ],
          },
        },
      });
      await this.scheduleRollover(
        session.id,
        videoSeq,
        this.chunkSeconds * 1000,
      );
      this.logger.log(
        `Passthrough recording ${session.id} started: video ${video.egressId}${audio ? `, audio ${audio.egressId}` : ''}`,
      );
      return session;
    } catch (error) {
      for (const egressId of started) {
        await this.stopEgressQuietly(egressId);
      }
      throw error;
    }
  }

  /** Stop every egress of a session that may still record (best effort). */
  async stopRecording(sessionId: string): Promise<void> {
    const chunks = await this.databaseService.replayChunk.findMany({
      where: { sessionId, status: { in: ['starting', 'active'] } },
    });
    for (const chunk of chunks) {
      await this.stopEgressQuietly(chunk.egressId);
    }
    if (chunks.length > 0) {
      await this.databaseService.replayChunk.updateMany({
        where: { id: { in: chunks.map((c) => c.id) } },
        data: { status: 'complete', endedAt: new Date() },
      });
    }
  }

  /** Whether an egress is one of the passthrough chunks (no longer the session's anchor). */
  async isChunkEgress(egressId: string): Promise<boolean> {
    const chunk = await this.databaseService.replayChunk.findUnique({
      where: { egressId },
      select: { id: true },
    });
    return chunk !== null;
  }

  /**
   * True when a passthrough session's anchor egress has moved on since
   * `session` was read: an ended egress seen then is a rolled-over chunk,
   * not the end of the recording.
   */
  async anchorMoved(session: EgressSession): Promise<boolean> {
    const current = await this.databaseService.egressSession.findUnique({
      where: { id: session.id },
      select: { egressId: true },
    });
    return current !== null && current.egressId !== session.egressId;
  }

  /**
   * Roll the video and the audio over to new chunks: the new ones start,
   * then the old ones stop (they overlap). `seq` is the video chunk the
   * caller expects to be current; `force` rolls whatever is current (a
   * snapshot wants the newest media in finished files). When the new video
   * doesn't record, both keep their current chunks; when only the new audio
   * doesn't, the audio keeps its current chunk until the next rollover.
   */
  async rollover(
    sessionId: string,
    seq: number,
    force = false,
  ): Promise<'rolled' | 'failed' | 'stale' | 'busy' | 'ended'> {
    const lock = await this.lock(sessionId);
    if (!lock) return 'busy';
    try {
      const session = await this.databaseService.egressSession.findUnique({
        where: { id: sessionId },
      });
      if (
        !session ||
        session.status !== 'active' ||
        session.recording !== 'passthrough'
      ) {
        if (session) await this.stopRecording(session.id);
        return 'ended';
      }
      const current = await this.databaseService.replayChunk.findFirst({
        where: { sessionId, kind: 'video', status: 'active' },
        orderBy: { seq: 'desc' },
      });
      if (!current) return 'ended';
      if (!force && current.seq !== seq) return 'stale';

      // After the highest seq used so far: failed attempts keep their rows
      const last = await this.databaseService.replayChunk.findFirst({
        where: { sessionId, kind: 'video' },
        orderBy: { seq: 'desc' },
        select: { seq: true },
      });
      const nextSeq = Math.max(current.seq, last?.seq ?? 0) + 1;
      const filename = chunkFilename(nextSeq);
      let next: EgressInfo;
      try {
        next = await this.startTrack(
          session.roomName,
          session.segmentPath,
          filename,
          current.trackId,
        );
      } catch (error) {
        this.logger.warn(
          `Rollover of ${sessionId}: next chunk did not start: ${getErrorMessage(error)}`,
        );
        return 'failed';
      }
      const row = await this.databaseService.replayChunk.create({
        data: {
          sessionId,
          kind: 'video',
          seq: nextSeq,
          egressId: next.egressId,
          trackId: current.trackId,
          filename,
          status: 'starting',
        },
      });
      const currentAudio = await this.databaseService.replayChunk.findFirst({
        where: { sessionId, kind: 'audio', status: 'active' },
        orderBy: { seq: 'desc' },
      });
      const nextAudio = currentAudio
        ? await this.startChunkRow(session, currentAudio, nextSeq)
        : null;

      const active = await this.waitForStatus(
        next.egressId,
        'active',
        START_WAIT_MS,
      );
      if (!active) {
        await this.failChunk(next.egressId, row.id);
        if (nextAudio) {
          await this.failChunk(nextAudio.egressId, nextAudio.id);
        }
        this.logger.warn(
          `Rollover of ${sessionId}: chunk ${nextSeq} never recorded; keeping chunk ${current.seq}`,
        );
        return 'failed';
      }
      await this.databaseService.replayChunk.update({
        where: { id: row.id },
        data: { status: 'active', startedAtNs: active.startedAt },
      });
      let audioRolled = false;
      if (nextAudio) {
        const audioActive = await this.waitForStatus(
          nextAudio.egressId,
          'active',
          START_WAIT_MS,
        );
        if (audioActive) {
          await this.databaseService.replayChunk.update({
            where: { id: nextAudio.id },
            data: { status: 'active', startedAtNs: audioActive.startedAt },
          });
          audioRolled = true;
        } else {
          await this.failChunk(nextAudio.egressId, nextAudio.id);
          this.logger.warn(
            `Rollover of ${sessionId}: audio chunk ${nextSeq} never recorded; keeping audio chunk ${currentAudio!.seq}`,
          );
        }
      }
      // Move the anchor before stopping the old chunk, so its egress_ended
      // isn't taken for the end of the recording.
      await this.databaseService.egressSession.update({
        where: { id: sessionId },
        data: { egressId: next.egressId },
      });
      const ending = [current, ...(audioRolled ? [currentAudio!] : [])];
      for (const chunk of ending) {
        await this.stopEgressQuietly(chunk.egressId);
      }
      // Egress v1.14 moves a file in place only when it has ended
      for (const chunk of ending) {
        await this.waitForStatus(chunk.egressId, 'ended');
        await this.databaseService.replayChunk.update({
          where: { id: chunk.id },
          data: { status: 'complete', endedAt: new Date() },
        });
      }
      return 'rolled';
    } finally {
      await this.unlock(sessionId, lock);
    }
  }

  /** Start the chunk after `current` (same kind and track) as `seq`; null if it didn't start. */
  private async startChunkRow(
    session: EgressSession,
    current: ReplayChunk,
    seq: number,
  ): Promise<ReplayChunk | null> {
    const filename =
      current.kind === 'audio' ? audioChunkFilename(seq) : chunkFilename(seq);
    try {
      const started = await this.startTrack(
        session.roomName,
        session.segmentPath,
        filename,
        current.trackId,
      );
      return await this.databaseService.replayChunk.create({
        data: {
          sessionId: session.id,
          kind: current.kind,
          seq,
          egressId: started.egressId,
          trackId: current.trackId,
          filename,
          status: 'starting',
        },
      });
    } catch (error) {
      this.logger.warn(
        `Rollover of ${session.id}: next ${current.kind} chunk did not start: ${getErrorMessage(error)}`,
      );
      return null;
    }
  }

  private async failChunk(egressId: string, rowId: string): Promise<void> {
    await this.stopEgressQuietly(egressId);
    await this.databaseService.replayChunk.update({
      where: { id: rowId },
      data: { status: 'failed', endedAt: new Date() },
    });
  }

  /** Queue the rollover step for chunk `seq` after `delayMs`. */
  async scheduleRollover(
    sessionId: string,
    seq: number,
    delayMs: number,
  ): Promise<void> {
    await this.rolloverQueue.add(
      'rollover',
      { sessionId, seq },
      {
        delay: delayMs,
        jobId: replayRolloverJobId(sessionId, seq, Date.now()),
      },
    );
  }

  /** Run one scheduled rollover step and queue the next (rollover processor). */
  async runScheduledRollover(data: ReplayRolloverJobData): Promise<void> {
    const result = await this.rollover(data.sessionId, data.seq);
    if (result === 'ended') return;
    if (result === 'busy') {
      await this.scheduleRollover(data.sessionId, data.seq, 5_000);
      return;
    }
    const current = await this.databaseService.replayChunk.findFirst({
      where: { sessionId: data.sessionId, kind: 'video', status: 'active' },
      orderBy: { seq: 'desc' },
      select: { seq: true },
    });
    if (!current) return;
    // A failed start keeps the current chunk recording: try again sooner.
    const delay = result === 'failed' ? 5_000 : this.chunkSeconds * 1000;
    await this.scheduleRollover(data.sessionId, current.seq, delay);
  }

  /** Buffer length so far (session info): finished chunks plus the live one. */
  async bufferedSeconds(sessionId: string): Promise<{
    seconds: number;
    chunks: number;
    startedAt: Date | null;
  }> {
    const chunks = await this.databaseService.replayChunk.findMany({
      where: {
        sessionId,
        kind: 'video',
        status: { in: ['active', 'complete'] },
      },
      orderBy: { seq: 'asc' },
    });
    const present = await this.presentChunks(sessionId, chunks);
    if (present.length === 0) return { seconds: 0, chunks: 0, startedAt: null };
    const first = present[0].startedAtNs!;
    const seconds = Math.max(
      0,
      (Date.now() - Number(first / 1_000_000n)) / 1000,
    );
    return {
      seconds: Math.min(seconds, SNAPSHOT_MAX_SECONDS),
      chunks: present.length,
      startedAt: new Date(Number(first / 1_000_000n)),
    };
  }

  // ---------------------------------------------------------------------------
  // Snapshot (preview)
  // ---------------------------------------------------------------------------

  /**
   * Snapshot the buffer (its last SNAPSHOT_MAX_SECONDS) into one WebM: rolls
   * the video over first so the newest frames are in a finished file.
   */
  async createSnapshot(
    userId: string,
    session: EgressSession,
  ): Promise<ReplaySnapshot> {
    const rolled = await this.rollover(session.id, -1, true);
    if (rolled === 'busy') {
      // A scheduled rollover holds the lock: it finishes the same chunk.
      await this.waitForUnlock(session.id);
    }

    const chunks = await this.databaseService.replayChunk.findMany({
      where: { sessionId: session.id, kind: 'video', status: 'complete' },
      orderBy: { seq: 'asc' },
    });
    const present = await this.presentChunks(session.id, chunks);
    if (present.length === 0) throw warmingUp();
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
        chunks: present,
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
    chunks: ReplayChunk[];
  }): Promise<ReplaySnapshot> {
    const { userId, session, snapshotId, dir, sessionDir } = params;
    const probed: (PlanChunk & {
      egressId: string;
      width: number;
      height: number;
    })[] = [];
    for (const chunk of params.chunks.slice(
      -Math.ceil(SNAPSHOT_MAX_SECONDS / 10),
    )) {
      let file = this.chunkPath(session, chunk.filename);
      try {
        // The snapshot keeps its own link to each chunk: the segment cleanup
        // removes chunks from the session directory after
        // REPLAY_SEGMENT_CLEANUP_AGE_MINUTES, and a trim can stay open longer.
        file = await keepFile(file, dir);
        const probe = await probeVideo(file);
        if (probe.durationSeconds > 0) {
          probed.push({
            egressId: chunk.egressId,
            path: file,
            startedAtNs: chunk.startedAtNs!,
            durationSeconds: probe.durationSeconds,
            startSeconds: probe.startSeconds,
            width: probe.width,
            height: probe.height,
          });
        }
      } catch (error) {
        this.logger.warn(
          `Skipping unreadable chunk ${file}: ${getErrorMessage(error)}`,
        );
      }
    }
    if (probed.length === 0) throw warmingUp();
    await this.setJoins(probed);

    // The audio chunks that cover the video (one more than the video's
    // count: an audio chunk can start just after its video chunk)
    const audioChunks = await this.presentChunks(
      session.id,
      await this.databaseService.replayChunk.findMany({
        where: { sessionId: session.id, kind: 'audio', status: 'complete' },
        orderBy: { seq: 'asc' },
      }),
    );
    const audio: (PlanChunk & { egressId: string })[] = [];
    for (const chunk of audioChunks.slice(-(probed.length + 1))) {
      let file = this.chunkPath(session, chunk.filename);
      try {
        file = await keepFile(file, dir);
        const probe = await probeVideo(file);
        if (probe.durationSeconds > 0) {
          audio.push({
            egressId: chunk.egressId,
            path: file,
            startedAtNs: chunk.startedAtNs!,
            durationSeconds: probe.durationSeconds,
            startSeconds: probe.startSeconds,
          });
        }
      } catch (error) {
        this.logger.warn(
          `Skipping unreadable audio chunk ${file}: ${getErrorMessage(error)}`,
        );
      }
    }
    if (audio.length === 0 && audioChunks.length > 0) {
      this.logger.warn(`Snapshot of ${session.id} without audio`);
    }
    await this.setAudioJoins(audio);

    const plan = buildRecordingPlan({
      chunks: probed,
      audio,
      windowSeconds: SNAPSHOT_MAX_SECONDS,
      avOffsetMs: this.avOffsetMs,
    });

    const concatPath = path.join(dir, SNAPSHOT_PLAN_FILE);
    const output = path.join(dir, SNAPSHOT_PREVIEW_FILE);
    await fs.writeFile(concatPath, plan.concat);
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
      width: Math.max(...probed.map((c) => c.width)),
      height: Math.max(...probed.map((c) => c.height)),
    };
    await this.redis.set(
      snapshotKey(snapshotId),
      JSON.stringify(snapshot),
      'EX',
      SNAPSHOT_TTL_SECONDS,
    );
    this.logger.log(
      `Snapshot ${snapshotId} of ${session.id}: ${plan.durationSeconds.toFixed(1)}s from ${probed.length} chunks`,
    );
    return snapshot;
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
        concat: snapshot.plan.concat,
        durationSeconds: snapshot.plan.durationSeconds,
        startWallMs: snapshot.plan.startWallMs,
        audioOffsetSeconds: snapshot.plan.audioOffsetSeconds,
        audioParts: snapshot.plan.audioParts,
        width: snapshot.width,
        height: snapshot.height,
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

  /** Set each video chunk's join with the next (see findJoin). */
  private async setJoins(
    chunks: (PlanChunk & { egressId: string })[],
  ): Promise<void> {
    for (let i = 0; i + 1 < chunks.length; i++) {
      chunks[i].joinSeconds = await this.joinOf(chunks[i], chunks[i + 1], () =>
        this.videoJoin(chunks[i], chunks[i + 1]),
      );
    }
  }

  /**
   * Set each audio chunk's join with the next (see findAudioJoin). The
   * splice goes AUDIO_SPLICE_LEAD_SECONDS into the overlap rather than at
   * the next chunk's start: a new Opus stream's first frames are quieter
   * while its encoder settles, which shows as a dip at the join.
   */
  private async setAudioJoins(
    chunks: (PlanChunk & { egressId: string })[],
  ): Promise<void> {
    // ffprobe's duration counts from the first packet
    const ends = chunks.map((c) => (c.startSeconds ?? 0) + c.durationSeconds);
    for (let i = 0; i + 1 < chunks.length; i++) {
      const prev = chunks[i];
      const next = chunks[i + 1];
      const join =
        (await this.joinOf(prev, next, () => this.audioJoin(prev, next))) ??
        wallJoinSeconds(prev, next);
      const prevEnd = ends[i];
      const lead = Math.min(
        AUDIO_SPLICE_LEAD_SECONDS,
        Math.max(0, (prevEnd - join) / 2),
      );
      prev.joinSeconds = join + lead;
      next.startSeconds = (next.startSeconds ?? 0) + lead;
    }
  }

  private async videoJoin(prev: PlanChunk, next: PlanChunk) {
    return findJoin(
      await probePackets(prev.path),
      await probePackets(next.path),
      {
        confirm: JOIN_CONFIRM,
        expectedSeconds: wallJoinSeconds(prev, next),
        maxOffsetSeconds: JOIN_MAX_OFFSET_SECONDS,
      },
    );
  }

  private async audioJoin(prev: PlanChunk, next: PlanChunk) {
    const expected = wallJoinSeconds(prev, next);
    const from = Math.max(0, expected - JOIN_MAX_OFFSET_SECONDS);
    return findAudioJoin(
      await decodePcm(prev.path, from, 2 * JOIN_MAX_OFFSET_SECONDS + 0.3),
      from,
      await decodePcm(next.path, 0, 0.3),
    );
  }

  /** Where `next` takes over from `prev`, cached; null to fall back to wall times. */
  private async joinOf(
    prev: PlanChunk & { egressId: string },
    next: PlanChunk & { egressId: string },
    find: () => Promise<number | null>,
  ): Promise<number | null> {
    const key = `${prev.egressId}>${next.egressId}`;
    if (this.joins.has(key)) return this.joins.get(key)!;
    let join: number | null = null;
    try {
      join = await find();
    } catch (error) {
      this.logger.warn(
        `Could not match ${next.path} to ${prev.path}: ${getErrorMessage(error)}`,
      );
    }
    if (join === null) {
      this.logger.warn(
        `No match for the start of ${next.path} in ${prev.path}: splicing by wall time`,
      );
    }
    if (this.joins.size >= 1000) {
      const oldest = this.joins.keys().next();
      if (!oldest.done) this.joins.delete(oldest.value);
    }
    this.joins.set(key, join);
    return join;
  }

  private chunkPath(session: EgressSession, filename: string): string {
    return path.join(this.sessionDir(session), filename);
  }

  /**
   * Chunks that have a start time and whose file still exists (cleanup
   * removes old ones). A chunk still recording counts without its file
   * (egress v1.14 writes it elsewhere until it ends).
   */
  private async presentChunks(
    sessionId: string,
    chunks: ReplayChunk[],
  ): Promise<ReplayChunk[]> {
    if (chunks.length === 0) return [];
    const session = await this.databaseService.egressSession.findUnique({
      where: { id: sessionId },
    });
    if (!session) return [];
    const present: ReplayChunk[] = [];
    for (const chunk of chunks) {
      if (chunk.startedAtNs === null) continue;
      if (chunk.status === 'active') {
        present.push(chunk);
        continue;
      }
      try {
        await fs.access(this.chunkPath(session, chunk.filename));
        present.push(chunk);
      } catch {
        // Removed by the segment cleanup: older than the buffer
      }
    }
    return present;
  }

  private async startTrack(
    roomName: string,
    segmentPath: string,
    filename: string,
    trackId: string,
  ): Promise<EgressInfo> {
    return this.egressClient.startTrackEgress(
      roomName,
      new DirectFileOutput({
        filepath: `${this.egressOutputPath}/${segmentPath}/${filename}`,
      }),
      trackId,
    );
  }

  /** Poll an egress until it records ('active') or is over ('ended'); null on failure or timeout. */
  private async waitForStatus(
    egressId: string,
    want: 'active' | 'ended',
    timeoutMs = EGRESS_WAIT_MS,
  ): Promise<EgressInfo | null> {
    const deadline = Date.now() + timeoutMs;
    while (Date.now() < deadline) {
      try {
        const [info] = await this.egressClient.listEgress({ egressId });
        if (info) {
          const failed =
            info.status === EgressStatus.EGRESS_FAILED ||
            info.status === EgressStatus.EGRESS_ABORTED;
          if (want === 'active') {
            if (info.status === EgressStatus.EGRESS_ACTIVE) return info;
            if (failed || info.status === EgressStatus.EGRESS_COMPLETE) {
              return null;
            }
          } else if (
            failed ||
            info.status === EgressStatus.EGRESS_COMPLETE ||
            info.status === EgressStatus.EGRESS_LIMIT_REACHED
          ) {
            return info;
          }
        }
      } catch (error) {
        this.logger.debug(
          `listEgress ${egressId} failed: ${getErrorMessage(error)}`,
        );
      }
      await new Promise((resolve) => setTimeout(resolve, 250));
    }
    return null;
  }

  private async stopEgressQuietly(egressId: string): Promise<void> {
    try {
      await this.egressClient.stopEgress(egressId);
    } catch (error) {
      this.logger.debug(`stopEgress ${egressId}: ${getErrorMessage(error)}`);
    }
  }

  private async lock(sessionId: string): Promise<string | null> {
    const token = randomUUID();
    const ok = await this.redis.set(
      lockKey(sessionId),
      token,
      'PX',
      LOCK_TTL_MS,
      'NX',
    );
    return ok === 'OK' ? token : null;
  }

  private async unlock(sessionId: string, token: string): Promise<void> {
    // Delete only our own lock (it may have expired and been taken)
    await this.redis.eval(
      "if redis.call('get', KEYS[1]) == ARGV[1] then return redis.call('del', KEYS[1]) else return 0 end",
      1,
      lockKey(sessionId),
      token,
    );
  }

  private async waitForUnlock(sessionId: string): Promise<void> {
    const deadline = Date.now() + LOCK_TTL_MS;
    while (
      Date.now() < deadline &&
      (await this.redis.exists(lockKey(sessionId)))
    ) {
      await new Promise((resolve) => setTimeout(resolve, 200));
    }
  }
}

export function chunkFilename(seq: number): string {
  return `v-${String(seq).padStart(6, '0')}.webm`;
}

/** File name of audio chunk `seq` in a session's directory */
export function audioChunkFilename(seq: number): string {
  return `a-${String(seq).padStart(6, '0')}.ogg`;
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

function lockKey(sessionId: string): string {
  return `replay:rollover-lock:${sessionId}`;
}
