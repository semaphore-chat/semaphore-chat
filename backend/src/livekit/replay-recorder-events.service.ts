import {
  Inject,
  Injectable,
  Logger,
  OnApplicationBootstrap,
  OnModuleDestroy,
} from '@nestjs/common';
import { Cron } from '@nestjs/schedule';
import type { Redis } from 'ioredis';
import { hostname } from 'os';
import * as path from 'path';
import { DatabaseService } from '@/database/database.service';
import { REDIS_CLIENT } from '@/redis/redis.constants';
import { getErrorMessage } from '@/common/utils/error.utils';
import { LivekitReplayService } from './livekit-replay.service';
import { ReplayPassthroughService } from './replay-passthrough.service';
import { recorderKeys } from './replay-recorder.util';

/** Consumer group of the backend on the recorder's events stream. */
export const RECORDER_EVENTS_GROUP = 'backend';
/** `failed` events in a row (no chunk between) after which a recording is given up. */
export const RECORDER_MAX_FAILURES = 3;
/** Entries another consumer left unacknowledged this long are taken over. */
const CLAIM_IDLE_MS = 60_000;
/** How often pending entries of dead consumers are looked for. */
const CLAIM_EVERY_MS = 30_000;
/** Times one entry is retried before it is dropped (logged). */
const MAX_ATTEMPTS = 5;
/** How long a read blocks waiting for new entries. */
const BLOCK_MS = 5_000;
/** A passthrough session younger than this may not be in `want` yet. */
const RECONCILE_GRACE_MS = 60_000;

type StreamEntry = [id: string, fields: string[]];
type StreamReply = [key: string, entries: StreamEntry[]][] | null;

/** One recorder event, its fields as strings (recorder/README.md). */
export type RecorderEvent = Record<string, string>;

function failuresKey(sessionId: string): string {
  return `replay:recorder-failures:${sessionId}`;
}

/**
 * Reads the replay recorder's events stream (`replay:rec:events`) in a
 * consumer group, so each event is handled by one API replica, and turns
 * them into ReplayChunk rows and session ends. Handling is idempotent: a
 * chunk is keyed by (session, seq), so an entry handled twice (a replica
 * died before acknowledging it) changes nothing. Sequence numbers can skip
 * (the recorder skips numbers whose file exists and drops chunks it couldn't
 * write); the snapshot planner treats the time gap as a new segment.
 *
 * Also reconciles every minute: `want` entries whose session is over are
 * removed, and active sessions whose share ended or that the recorder no
 * longer has are closed.
 */
@Injectable()
export class ReplayRecorderEventsService
  implements OnApplicationBootstrap, OnModuleDestroy
{
  private readonly logger = new Logger(ReplayRecorderEventsService.name);
  private readonly consumer = `${hostname()}-${process.pid}`;
  private reader: Redis | null = null;
  private running = false;
  private loop: Promise<void> | null = null;
  private readonly attempts = new Map<string, number>();
  private reconcileInProgress = false;

  constructor(
    @Inject(REDIS_CLIENT) private readonly redis: Redis,
    private readonly databaseService: DatabaseService,
    private readonly passthrough: ReplayPassthroughService,
    private readonly livekitReplayService: LivekitReplayService,
  ) {}

  onApplicationBootstrap(): void {
    // A blocking read needs its own connection
    this.reader = this.redis.duplicate();
    this.running = true;
    this.loop = this.run();
  }

  async onModuleDestroy(): Promise<void> {
    this.running = false;
    this.reader?.disconnect();
    await this.loop?.catch(() => undefined);
  }

  private async run(): Promise<void> {
    let lastClaim = 0;
    let backoff = 1000;
    let ready = false;
    while (this.running) {
      try {
        if (!ready) {
          await this.ensureGroup();
          // Our own unacknowledged entries first (a restart with the same name)
          await this.drain('0');
          ready = true;
        }
        if (Date.now() - lastClaim >= CLAIM_EVERY_MS) {
          lastClaim = Date.now();
          await this.claimAbandoned();
        }
        await this.drain('>', BLOCK_MS);
        backoff = 1000;
      } catch (error) {
        if (!this.running) return;
        this.logger.warn(
          `Replay recorder events: ${getErrorMessage(error)} (retrying in ${backoff} ms)`,
        );
        await new Promise((resolve) => setTimeout(resolve, backoff));
        backoff = Math.min(backoff * 2, 30_000);
        ready = false;
      }
    }
  }

  private async ensureGroup(): Promise<void> {
    try {
      // From the start of the stream: events written before the group
      // existed are handled too (handling is idempotent)
      await this.reader!.xgroup(
        'CREATE',
        recorderKeys.events,
        RECORDER_EVENTS_GROUP,
        '0',
        'MKSTREAM',
      );
    } catch (error) {
      if (!getErrorMessage(error).includes('BUSYGROUP')) throw error;
    }
  }

  /** Read and handle entries: `>` for new ones (blocking), `0` for our pending ones. */
  private async drain(from: '>' | '0', blockMs?: number): Promise<void> {
    for (;;) {
      const args: (string | number)[] = [
        'GROUP',
        RECORDER_EVENTS_GROUP,
        this.consumer,
        'COUNT',
        100,
      ];
      if (blockMs !== undefined) args.push('BLOCK', blockMs);
      args.push('STREAMS', recorderKeys.events, from);
      const reply = await (
        this.reader as unknown as {
          xreadgroup(...a: (string | number)[]): Promise<StreamReply>;
        }
      ).xreadgroup(...args);
      const entries = reply?.[0]?.[1] ?? [];
      for (const [id, fields] of entries) {
        await this.handleEntry(id, fields);
      }
      // New entries: one batch per loop turn; pending ones: until none left
      if (from === '>' || entries.length === 0) return;
    }
  }

  /** Take over entries that a consumer (a replica that died) left unacknowledged. */
  private async claimAbandoned(): Promise<void> {
    let cursor = '0-0';
    do {
      const reply = (await this.reader!.xautoclaim(
        recorderKeys.events,
        RECORDER_EVENTS_GROUP,
        this.consumer,
        CLAIM_IDLE_MS,
        cursor,
        'COUNT',
        100,
      )) as [string, (StreamEntry | null)[], ...unknown[]];
      cursor = reply[0];
      for (const entry of reply[1]) {
        // Deleted from the stream (trimmed) since it was read: nil
        if (entry) await this.handleEntry(entry[0], entry[1]);
      }
    } while (cursor !== '0-0' && this.running);
  }

  private async handleEntry(id: string, fields: string[] | null) {
    const event: RecorderEvent = {};
    for (let i = 0; fields && i + 1 < fields.length; i += 2) {
      event[fields[i]] = fields[i + 1];
    }
    try {
      await this.handleEvent(event);
    } catch (error) {
      const tries = (this.attempts.get(id) ?? 0) + 1;
      if (tries < MAX_ATTEMPTS) {
        this.attempts.set(id, tries);
        this.logger.warn(
          `Recorder event ${id} (${event.type} ${event.sessionId}) failed, will retry: ${getErrorMessage(error)}`,
        );
        return; // stays pending; claimed again after CLAIM_IDLE_MS
      }
      this.logger.error(
        `Dropping recorder event ${id} (${event.type} ${event.sessionId}) after ${tries} attempts: ${getErrorMessage(error)}`,
      );
    }
    this.attempts.delete(id);
    await this.reader!.xack(recorderKeys.events, RECORDER_EVENTS_GROUP, id);
  }

  /** Handle one event. Throws to have it retried. */
  async handleEvent(event: RecorderEvent): Promise<void> {
    const sessionId = event.sessionId;
    if (!sessionId) return;
    const session = await this.databaseService.egressSession.findUnique({
      where: { id: sessionId },
      select: { id: true, status: true, recording: true },
    });
    if (
      !session ||
      session.recording !== 'passthrough' ||
      session.status !== 'active'
    ) {
      // Over (its directory is gone) or not ours
      this.logger.debug(
        `Ignoring recorder ${event.type} for inactive session ${sessionId}`,
      );
      return;
    }
    switch (event.type) {
      case 'started':
        this.logger.log(
          `Recorder ${event.recorder} started recording ${sessionId}`,
        );
        return;
      case 'chunk':
        await this.handleChunk(sessionId, event);
        return;
      case 'ended':
        if (event.reason === 'unpublished' || event.reason === 'left') {
          this.logger.log(`Recording ${sessionId} ended: ${event.reason}`);
          await this.passthrough.unwant(sessionId);
          await this.livekitReplayService.endPassthroughSession(
            sessionId,
            'stopped',
          );
        }
        // 'stopped': the backend removed it from `want` (the stop path)
        return;
      case 'failed':
        await this.handleFailed(sessionId, event);
        return;
      default:
        this.logger.debug(`Ignoring recorder event type ${event.type}`);
    }
  }

  private async handleChunk(sessionId: string, event: RecorderEvent) {
    const seq = Number(event.seq);
    const startSeconds = Number(event.startSeconds);
    const durationSeconds =
      event.durationSeconds !== undefined
        ? Number(event.durationSeconds)
        : null;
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
      path.basename(file) !== file ||
      !file.endsWith('.webm')
    ) {
      this.logger.warn(
        `Ignoring malformed chunk event for ${sessionId}: ${JSON.stringify(event)}`,
      );
      return;
    }
    // Idempotent: the first report of a (session, seq) wins
    await this.databaseService.replayChunk.upsert({
      where: { sessionId_seq: { sessionId, seq } },
      create: {
        sessionId,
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
      },
      update: {},
    });
    await this.redis.del(failuresKey(sessionId));
  }

  private async handleFailed(sessionId: string, event: RecorderEvent) {
    const key = failuresKey(sessionId);
    const failures = await this.redis.incr(key);
    await this.redis.expire(key, 600);
    this.logger.warn(
      `Recorder couldn't record ${sessionId} (${failures} of ${RECORDER_MAX_FAILURES}): ${event.error}`,
    );
    if (failures < RECORDER_MAX_FAILURES) return; // the recorder retries
    await this.passthrough.unwant(sessionId);
    await this.livekitReplayService.endPassthroughSession(
      sessionId,
      'failed',
      event.error || 'The replay recorder could not record the share',
    );
    await this.redis.del(key);
  }

  /** See the class comment. */
  @Cron('*/1 * * * *')
  async reconcile(): Promise<void> {
    if (this.reconcileInProgress) return;
    this.reconcileInProgress = true;
    try {
      const wanted = new Set(await this.passthrough.wantedSessions());
      const active = await this.databaseService.egressSession.findMany({
        where: { recording: 'passthrough', status: 'active' },
        select: { id: true, startedAt: true },
      });
      const activeIds = new Set(active.map((s) => s.id));
      for (const id of wanted) {
        if (!activeIds.has(id)) {
          this.logger.warn(`Removing recording ${id} (session over) from want`);
          await this.passthrough.unwant(id);
        }
      }
      for (const session of active) {
        if (await this.passthrough.shareEnded(session.id)) {
          await this.passthrough.unwant(session.id);
          await this.livekitReplayService.endPassthroughSession(
            session.id,
            'stopped',
          );
        } else if (
          !wanted.has(session.id) &&
          Date.now() - session.startedAt.getTime() > RECONCILE_GRACE_MS
        ) {
          await this.livekitReplayService.endPassthroughSession(
            session.id,
            'failed',
            'The replay recorder lost this recording',
          );
        }
      }
    } catch (error) {
      this.logger.warn(
        `Replay recorder reconcile failed: ${getErrorMessage(error)}`,
      );
    } finally {
      this.reconcileInProgress = false;
    }
  }
}
