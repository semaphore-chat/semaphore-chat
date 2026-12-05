/**
 * Replay worker entrypoint: `node dist/src/worker.js` (same image as the API).
 *
 * Encodes passthrough replay clips (REPLAY_RECORDING=passthrough) so the API
 * never runs a video encode. Give it its own CPU (or a hardware encoder, see
 * REPLAY_ENCODER) and mount the replay volume where the API has it. It exits
 * at start unless a one-frame test encode with REPLAY_ENCODER (and
 * REPLAY_ENCODER_DEVICE) works.
 */
import { Logger } from '@nestjs/common';
import { NestFactory } from '@nestjs/core';
import { ReplayWorkerModule } from './replay-worker/replay-worker.module';
import { replayEncoderSettings } from './livekit/replay-recording.config';
import { runFfmpeg } from './livekit/ffmpeg-exec';
import { checkEncoder } from './replay-worker/encoder-check';

async function bootstrap(): Promise<void> {
  const logger = new Logger('ReplayWorker');
  const settings = replayEncoderSettings(process.env);
  // Encodes one frame with the configured encoder and device first
  const problem = await checkEncoder(settings, runFfmpeg);
  if (problem) {
    logger.error(problem);
    process.exit(1);
  }
  const app = await NestFactory.createApplicationContext(ReplayWorkerModule);
  app.enableShutdownHooks();
  logger.log(`Replay worker encoding clips with ${settings.encoder}`);
}

bootstrap().catch((error: unknown) => {
  new Logger('ReplayWorker').error(
    error instanceof Error ? (error.stack ?? error.message) : String(error),
  );
  process.exit(1);
});
