/**
 * Replay worker entrypoint: `node dist/src/worker.js` (same image as the API).
 *
 * Encodes passthrough replay clips (REPLAY_RECORDING=passthrough) so the API
 * never runs a video encode. Give it its own CPU (or a hardware encoder, see
 * REPLAY_ENCODER) and mount the replay volume where the API has it.
 */
import { Logger } from '@nestjs/common';
import { NestFactory } from '@nestjs/core';
import { ReplayWorkerModule } from './replay-worker/replay-worker.module';
import { replayEncoderSettings } from './livekit/replay-recording.config';
import { runFfmpeg } from './livekit/ffmpeg-exec';

async function bootstrap(): Promise<void> {
  const logger = new Logger('ReplayWorker');
  const settings = replayEncoderSettings(process.env);
  const encoders = await runFfmpeg(['-hide_banner', '-encoders'], {
    timeoutMs: 15_000,
  });
  if (!new RegExp(`\\s${settings.encoder}\\s`).test(encoders)) {
    logger.error(
      `REPLAY_ENCODER=${settings.encoder}, but this ffmpeg has no such encoder`,
    );
    process.exit(1);
  }
  const app = await NestFactory.createApplicationContext(ReplayWorkerModule);
  app.enableShutdownHooks();
  logger.log(`Replay worker encoding clips with ${settings.encoder}`);
}

void bootstrap();
