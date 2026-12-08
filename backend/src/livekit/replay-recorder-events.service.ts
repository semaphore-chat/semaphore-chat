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
import { Prisma } from '@prisma/client';
import { DatabaseService } from '@/database/database.service';
import { REDIS_CLIENT } from '@/redis/redis.constants';
import { getErrorMessage } from '@/common/utils/error.utils';
import { LivekitReplayService } from './livekit-replay.service';
import { ReplayPassthroughService } from './replay-passthrough.service';
import {
  RECORDER_EVENTS_GROUP,
  RecorderEvent,
  eventFields,
  parseChunkEvent,
  recorderKeys,
} from './replay-recorder.util';

/** `failed` events in a row (no chunk between) after which a recording is given up. */
export const RECORDER_MAX_FAILURES = 3;
/** Entries another consumer left unacknowledged this long are taken over. */
const CLAIM_IDLE_MS = 60_000;
/** How often pending entries of dead consumers are looked for. */
const CLAIM_EVERY_MS = 30_000;
/**
 * Times an entry that fails is tried before it is dropped (acknowledged,
 * logged as an error). Only entries that fail because the database or
 * Redis can't be reached are exempt: they stay pending, are never dropped,
 * and are retried with a growing pause (isConnectivityError).
 */
const MAX_ATTEMPTS = 5;
/** First and longest pause after an entry failed for a transient reason. */
const BACKOFF_MIN_MS = 1_000;
const BACKOFF_MAX_MS = 30_000;
/** Consumers (old replicas) idle this long with nothing pending are removed from the group. */
const STALE_CONSUMER_IDLE_MS = 60 * 60 * 1000;
/** Lock that keeps the per-minute reconcile to one replica. */
const RECONCILE_LOCK_KEY = 'replay:recorder-reconcile-lock';
const RECONCILE_LOCK_MS = 55_000;
/** How long a read blocks waiting for new entries. */
const BLOCK_MS = 5_000;
/** A passthrough session younger than this may not be in `want` yet. */
const RECONCILE_GRACE_MS = 60_000;

type StreamEntry = [id: string, fields: string[]];
type StreamReply = [key: string, entries: StreamEntry[]][] | null;

/** An entry failed because a dependency is unreachable; it is retried later. */
class TransientEventError extends Error {}

/** Prisma: can't reach / timed out / connection closed / pool timeout. */
const PRISMA_CONNECTIVITY_CODES = ['P1001', 'P1002', 'P1008', 'P1017', 'P2024'];
/** Socket errors of a database or Redis connection. */
const SOCKET_ERROR_CODES = [
  'ECONNREFUSED',
  'ECONNRESET',
  'ETIMEDOUT',
  'EPIPE',
  'ENOTFOUND',
  'EAI_AGAIN',
  'EHOSTUNREACH',
  'ENETUNREACH',
];
/** ioredis errors while its connection is down. */
const REDIS_CONNECTIVITY_MESSAGES = [
  'Connection is closed',
  "Stream isn't writeable",
  'Reached the max retries per request limit',
];

/**
 * Whether an error handling an event means the database or Redis can't be
 * reached right now (so the event should wait, however long), as opposed
 * to anything else: a bad event, a constraint, a bug. Only known
 * connectivity errors count; an unknown error is not one, so a poison
 * entry can't stall the consumer.
 */
export function isConnectivityError(error: unknown): boolean {
  for (let e: unknown = error, depth = 0; e && depth < 3; depth++) {
    if (e instanceof Prisma.PrismaClientInitializationError) return true;
    if (
      e instanceof Prisma.PrismaClientKnownRequestError &&
      PRISMA_CONNECTIVITY_CODES.includes(e.code)
    ) {
      return true;
    }
    if (e instanceof Error) {
      const { code } = e as NodeJS.ErrnoException;
      if (code && SOCKET_ERROR_CODES.includes(code)) return true;
      if (e.name === 'MaxRetriesPerRequestError') return true;
      const message = e.message;
      if (REDIS_CONNECTIVITY_MESSAGES.some((m) => message.includes(m))) {
        return true;
      }
    }
    e = (e as { cause?: unknown }).cause;
  }
  return false;
}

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
 * Also reconciles every minute (on one replica): `want` entries whose
 * session is over are removed, and active sessions whose share ended or that
 * the recorder no longer has are closed.
 *
 * Runs only with REPLAY_RECORDING=passthrough; composite recording never
 * touches the recorder's keys.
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
    if (this.passthrough.recordingMode !== 'passthrough') return;
    // A blocking read needs its own connection
    this.reader = this.redis.duplicate();
    this.running = true;
    this.loop = this.run();
  }

  async onModuleDestroy(): Promise<void> {
    if (!this.running) return;
    this.running = false;
    this.reader?.disconnect();
    await this.loop?.catch(() => undefined);
    await this.removeConsumer(this.consumer, true).catch(() => undefined);
  }

  private async run(): Promise<void> {
    let lastClaim = 0;
    let backoff = BACKOFF_MIN_MS;
    let ready = false;
    while (this.running) {
      try {
        if (!ready) {
          await this.ensureGroup();
          // One pass over our own unacknowledged entries (a restart with
          // the same name, or entries left by a transient failure)
          await this.pendingPass();
          ready = true;
        }
        if (Date.now() - lastClaim >= CLAIM_EVERY_MS) {
          lastClaim = Date.now();
          await this.claimAbandoned();
          await this.removeStaleConsumers();
        }
        await this.readNew();
        backoff = BACKOFF_MIN_MS;
      } catch (error) {
        if (!this.running) return;
        this.logger.warn(
          `Replay recorder events: ${getErrorMessage(error)} (retrying in ${backoff} ms)`,
        );
        await new Promise((resolve) => setTimeout(resolve, backoff));
        backoff = Math.min(backoff * 2, BACKOFF_MAX_MS);
        // Start over with our pending entries, which include the one that failed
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

  private async xreadgroup(
    from: string,
    blockMs?: number,
  ): Promise<StreamEntry[]> {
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
    return reply?.[0]?.[1] ?? [];
  }

  /** New entries, one batch (blocks up to BLOCK_MS for them). */
  private async readNew(): Promise<void> {
    for (const [id, fields] of await this.xreadgroup('>', BLOCK_MS)) {
      await this.handleEntry(id, fields);
    }
  }

  /**
   * Our pending entries, each once: reading from `0` returns pending entries
   * after the given id, so the pass moves on past an entry that failed for
   * good instead of retrying it at once.
   */
  private async pendingPass(): Promise<void> {
    let after = '0';
    while (this.running) {
      const entries = await this.xreadgroup(after);
      if (entries.length === 0) return;
      for (const [id, fields] of entries) {
        await this.handleEntry(id, fields);
        after = id;
      }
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

  /**
   * Remove consumers of replicas that are gone (one name per process ever
   * started): idle for an hour with nothing pending. Entries they left
   * pending are claimed first (claimAbandoned), so none are lost.
   */
  private async removeStaleConsumers(): Promise<void> {
    const consumers = (await this.reader!.xinfo(
      'CONSUMERS',
      recorderKeys.events,
      RECORDER_EVENTS_GROUP,
    )) as unknown[][];
    for (const raw of consumers) {
      const info = fieldMap(raw);
      const name = String(info.name);
      if (
        name !== this.consumer &&
        Number(info.pending) === 0 &&
        Number(info.idle) > STALE_CONSUMER_IDLE_MS
      ) {
        await this.removeConsumer(name, false);
      }
    }
  }

  /** XGROUP DELCONSUMER, which drops pending entries: only with none pending. */
  private async removeConsumer(name: string, self: boolean): Promise<void> {
    const pending = await this.redis.xpending(
      recorderKeys.events,
      RECORDER_EVENTS_GROUP,
      '-',
      '+',
      1,
      name,
    );
    if (pending.length > 0) return;
    await this.redis.xgroup(
      'DELCONSUMER',
      recorderKeys.events,
      RECORDER_EVENTS_GROUP,
      name,
    );
    if (!self) this.logger.log(`Removed stale recorder event consumer ${name}`);
  }

  private async handleEntry(id: string, fields: string[] | null) {
    const event = eventFields(fields);
    try {
      await this.handleEvent(event);
    } catch (error) {
      if (isConnectivityError(error)) {
        // Stays pending, never dropped; the loop pauses and retries it
        throw new TransientEventError(
          `event ${id} (${event.type} ${event.sessionId}): ${getErrorMessage(error)}`,
        );
      }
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
      select: {
        id: true,
        status: true,
        recording: true,
        videoCodec: true,
        userId: true,
        channelId: true,
      },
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
        await this.handleChunk(
          sessionId,
          event,
          session.videoCodec,
          session.userId,
          session.channelId,
        );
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

  private async handleChunk(
    sessionId: string,
    event: RecorderEvent,
    sessionCodec: string | null,
    userId: string,
    channelId: string,
  ) {
    const chunk = parseChunkEvent(event);
    if (!chunk) {
      this.logger.warn(
        `Ignoring malformed chunk event for ${sessionId}: ${JSON.stringify(event)}`,
      );
      return;
    }
    // Idempotent: the first report of a (session, seq) wins
    await this.databaseService.replayChunk.upsert({
      where: { sessionId_seq: { sessionId, seq: chunk.seq } },
      create: { sessionId, ...chunk },
      update: {},
    });
    if (sessionCodec === null) {
      // LiveKit didn't list the track's codec when the share started: the
      // recording's is the share's (only while still unknown)
      await this.databaseService.egressSession.updateMany({
        where: { id: sessionId, videoCodec: null },
        data: { videoCodec: chunk.codec },
      });
    }
    await this.redis.del(failuresKey(sessionId));
    // The first chunk is the moment the buffer has something to capture: tell
    // its user now rather than wait for a timer that may have already passed.
    // Every chunk keeps the trim timeline current, and the event is a cheap
    // invalidate.
    this.livekitReplayService.notifySegmentsReady(sessionId, userId, channelId);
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
    if (this.passthrough.recordingMode !== 'passthrough') return;
    if (this.reconcileInProgress) return;
    this.reconcileInProgress = true;
    try {
      // One replica per minute: the lock is left to expire, not released
      const locked = await this.redis.set(
        RECONCILE_LOCK_KEY,
        this.consumer,
        'PX',
        RECONCILE_LOCK_MS,
        'NX',
      );
      if (locked !== 'OK') return;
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

/** XINFO's `[k1, v1, k2, v2, ...]` reply as an object. */
function fieldMap(raw: unknown[]): Record<string, unknown> {
  const out: Record<string, unknown> = {};
  for (let i = 0; i + 1 < raw.length; i += 2) out[String(raw[i])] = raw[i + 1];
  return out;
}
