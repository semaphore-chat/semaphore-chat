import { Inject, Injectable, Logger } from '@nestjs/common';
import type { Redis } from 'ioredis';
import { Counter, Gauge, register } from 'prom-client';
import { REDIS_CLIENT } from '@/redis/redis.constants';
import type { ReplayClipEncodeResult } from '@/jobs/jobs.types';
import { getErrorMessage } from '@/common/utils/error.utils';
import { REPLAY_WORKER_KEY_PREFIX } from './replay-recording.config';
import { failedEncoder } from './replay-media';

export const REPLAY_WORKERS_METRIC = 'semaphore_replay_workers';
export const REPLAY_CLIP_ENCODES_METRIC = 'semaphore_replay_clip_encodes_total';

/**
 * Replay worker metrics, on /api/metrics when METRICS_ENABLED=true (the
 * default prom-client registry the metrics module serves):
 * - semaphore_replay_workers{encoder}: live workers (heartbeat keys) by the
 *   encoder they checked at start.
 * - semaphore_replay_clip_encodes_total{encoder,result,fallback}: finished
 *   clip encodes by the worker's configured encoder (result ok|failed;
 *   fallback "true" when the hardware encoder failed and libx264 made the
 *   clip). A failure the worker didn't report (a crashed worker's stalled
 *   job) is encoder "unknown".
 */
@Injectable()
export class ReplayWorkerMetricsService {
  private readonly logger = new Logger(ReplayWorkerMetricsService.name);
  private readonly encodes: Counter<'encoder' | 'result' | 'fallback'>;

  constructor(@Inject(REDIS_CLIENT) private readonly redis: Redis) {
    this.encodes =
      (register.getSingleMetric(REPLAY_CLIP_ENCODES_METRIC) as
        Counter<'encoder' | 'result' | 'fallback'> | undefined) ??
      new Counter({
        name: REPLAY_CLIP_ENCODES_METRIC,
        help: "Finished replay clip encodes, by the worker's configured encoder, result (ok|failed) and whether libx264 stood in for a failed hardware encode.",
        labelNames: ['encoder', 'result', 'fallback'],
      });
    if (!register.getSingleMetric(REPLAY_WORKERS_METRIC)) {
      const workerEncoders = () => this.workerEncoders();
      new Gauge({
        name: REPLAY_WORKERS_METRIC,
        help: 'Live replay workers (heartbeat keys), by the clip encoder they run.',
        labelNames: ['encoder'],
        async collect() {
          this.reset();
          for (const [encoder, count] of await workerEncoders()) {
            this.set({ encoder }, count);
          }
        },
      });
    }
  }

  /**
   * Counts a finished encode: its result, or undefined and the failure
   * message when it failed.
   */
  recordEncode(
    result: ReplayClipEncodeResult | undefined,
    failure?: string,
  ): void {
    this.encodes.inc({
      encoder: result?.encoder ?? failedEncoder(failure) ?? 'unknown',
      result: result ? 'ok' : 'failed',
      fallback: String(result?.fallback ?? false),
    });
  }

  /** Live workers by encoder, from their heartbeat values. */
  async workerEncoders(): Promise<Map<string, number>> {
    const counts = new Map<string, number>();
    try {
      const keys: string[] = [];
      let cursor = '0';
      do {
        const [next, batch] = await this.redis.scan(
          cursor,
          'MATCH',
          `${REPLAY_WORKER_KEY_PREFIX}*`,
          'COUNT',
          100,
        );
        cursor = next;
        keys.push(...batch);
      } while (cursor !== '0');
      const values = keys.length ? await this.redis.mget(...keys) : [];
      for (const value of values) {
        if (value === null) continue;
        let encoder = 'unknown';
        try {
          encoder =
            (JSON.parse(value) as { encoder?: string }).encoder ?? encoder;
        } catch {
          // a heartbeat from before the value carried the encoder
        }
        counts.set(encoder, (counts.get(encoder) ?? 0) + 1);
      }
    } catch (error) {
      this.logger.warn(
        `Could not read replay worker heartbeats: ${getErrorMessage(error)}`,
      );
    }
    return counts;
  }
}
