import {
  Inject,
  Injectable,
  Logger,
  OnApplicationBootstrap,
  OnModuleDestroy,
} from '@nestjs/common';
import type { Redis } from 'ioredis';
import { hostname } from 'os';
import { REDIS_CLIENT } from '@/redis/redis.constants';
import { getErrorMessage } from '@/common/utils/error.utils';
import { REPLAY_WORKER_KEY_PREFIX } from '@/livekit/replay-recording.config';
import type { PreparedEncoder } from './encoder-check';
import { REPLAY_WORKER_ENCODER } from './replay-worker.constants';

/** How often the heartbeat is written, and how long one lives. */
const BEAT_EVERY_MS = 10_000;
const BEAT_TTL_SECONDS = 30;

/**
 * The replay worker's heartbeat (`replay:worker:<host>-<pid>`, TTL 30 s):
 * the API refuses clips (503) while no worker has one. Its value says what
 * the worker encodes with (`{at, encoder, device, tier, ffmpeg}`), for the API's
 * semaphore_replay_workers metric. BullMQ's own worker
 * count reads CLIENT LIST, which managed Redis services often refuse.
 */
@Injectable()
export class ReplayWorkerHeartbeatService
  implements OnApplicationBootstrap, OnModuleDestroy
{
  private readonly logger = new Logger(ReplayWorkerHeartbeatService.name);
  private readonly key = `${REPLAY_WORKER_KEY_PREFIX}${hostname()}-${process.pid}`;
  private timer: NodeJS.Timeout | null = null;

  constructor(
    @Inject(REDIS_CLIENT) private readonly redis: Redis,
    @Inject(REPLAY_WORKER_ENCODER) private readonly encoder: PreparedEncoder,
  ) {}

  onApplicationBootstrap(): void {
    void this.beat();
    this.timer = setInterval(() => void this.beat(), BEAT_EVERY_MS);
  }

  async onModuleDestroy(): Promise<void> {
    if (this.timer) clearInterval(this.timer);
    // Best effort (Redis may be closing): otherwise it expires in 30 s
    await this.redis.del(this.key).catch(() => undefined);
  }

  private async beat(): Promise<void> {
    try {
      await this.redis.set(
        this.key,
        JSON.stringify({
          at: Date.now(),
          encoder: this.encoder.settings.encoder,
          device: this.encoder.settings.device || undefined,
          tier: this.encoder.settings.tier,
          ffmpeg: this.encoder.ffmpegVersion,
        }),
        'EX',
        BEAT_TTL_SECONDS,
      );
    } catch (error) {
      this.logger.warn(`Heartbeat failed: ${getErrorMessage(error)}`);
    }
  }
}
