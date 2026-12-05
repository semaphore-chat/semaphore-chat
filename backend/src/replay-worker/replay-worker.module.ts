import { DynamicModule, Module } from '@nestjs/common';
import { ConfigModule } from '@nestjs/config';
import { JobsModule } from '@/jobs/jobs.module';
import { RedisModule } from '@/redis/redis.module';
import { ReplayClipEncodeProcessor } from './replay-clip-encode.processor';
import { ReplayWorkerHeartbeatService } from './replay-worker-heartbeat.service';
import type { PreparedEncoder } from './encoder-check';
import { REPLAY_WORKER_ENCODER } from './replay-worker.constants';

/**
 * The replay worker process (src/worker.ts): consumes clip encodes and
 * nothing else, and keeps a heartbeat the API checks before queueing one.
 * No HTTP server, database or sockets; it needs Redis and the
 * replay volume mounted at the same path as the API's REPLAY_SEGMENTS_PATH.
 * `encoder` is what worker.ts checked at start (prepareEncoder).
 */
@Module({})
export class ReplayWorkerModule {
  static register(encoder: PreparedEncoder): DynamicModule {
    return {
      module: ReplayWorkerModule,
      imports: [
        ConfigModule.forRoot({ isGlobal: true }),
        JobsModule,
        RedisModule,
      ],
      providers: [
        { provide: REPLAY_WORKER_ENCODER, useValue: encoder },
        ReplayClipEncodeProcessor,
        ReplayWorkerHeartbeatService,
      ],
    };
  }
}
