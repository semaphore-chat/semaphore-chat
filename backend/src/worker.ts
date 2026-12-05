/**
 * Replay worker entrypoint: `node dist/src/worker.js` (same image as the API).
 *
 * Encodes passthrough replay clips (REPLAY_RECORDING=passthrough) so the API
 * never runs a video encode. Give it its own CPU (or a hardware encoder, see
 * REPLAY_ENCODER) and mount the replay volume where the API has it. It exits
 * at start unless a one-frame test encode with REPLAY_ENCODER (on its render
 * node, for VAAPI/QSV) works. The replay worker image (Dockerfile.prod,
 * target replay-worker) bundles this file and an ffmpeg with every encoder.
 */
import { Logger } from '@nestjs/common';
import { NestFactory } from '@nestjs/core';
import { ReplayWorkerModule } from './replay-worker/replay-worker.module';
import { replayEncoderSettings } from './livekit/replay-recording.config';
import { runFfmpeg } from './livekit/ffmpeg-exec';
import { describeEncoder, prepareEncoder } from './replay-worker/encoder-check';

async function bootstrap(): Promise<void> {
  const logger = new Logger('ReplayWorker');
  const settings = replayEncoderSettings(process.env);
  // Finds the device and encodes one frame with the final arguments first
  const result = await prepareEncoder(settings, runFfmpeg);
  if (!result.ok) {
    logger.error(result.problem);
    process.exit(1);
  }
  const app = await NestFactory.createApplicationContext(
    ReplayWorkerModule.register(result.prepared),
  );
  app.enableShutdownHooks();
  logger.log(
    `Replay worker encoding clips with ${describeEncoder(result.prepared)}`,
  );
  for (const skipped of result.prepared.skippedTiers ?? []) {
    logger.warn(`Encoder tier not available, skipped: ${skipped}`);
  }
}

bootstrap().catch((error: unknown) => {
  new Logger('ReplayWorker').error(
    error instanceof Error ? (error.stack ?? error.message) : String(error),
  );
  process.exit(1);
});
