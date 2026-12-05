import { Module } from '@nestjs/common';
import { ConfigModule } from '@nestjs/config';
import { JobsModule } from '@/jobs/jobs.module';
import { ReplayClipEncodeProcessor } from './replay-clip-encode.processor';

/**
 * The replay worker process (src/worker.ts): consumes clip encodes and
 * nothing else. No HTTP server, database or sockets; it needs Redis and the
 * replay volume mounted at the same path as the API's REPLAY_SEGMENTS_PATH.
 */
@Module({
  imports: [ConfigModule.forRoot({ isGlobal: true }), JobsModule],
  providers: [ReplayClipEncodeProcessor],
})
export class ReplayWorkerModule {}
