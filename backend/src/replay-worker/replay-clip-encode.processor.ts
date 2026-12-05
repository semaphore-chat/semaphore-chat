import { Logger } from '@nestjs/common';
import { Processor, WorkerHost } from '@nestjs/bullmq';
import { Job } from 'bullmq';
import { promises as fs } from 'fs';
import { REPLAY_CLIP_ENCODE_QUEUE } from '@/jobs/jobs.constants';
import {
  ReplayClipEncodeJobData,
  ReplayClipEncodeResult,
} from '@/jobs/jobs.types';
import { clipEncodeArgs } from '@/livekit/replay-media';
import { runFfmpeg } from '@/livekit/ffmpeg-exec';
import { replayEncoderSettings } from '@/livekit/replay-recording.config';

/** Clips encoded at once by one worker process (REPLAY_CLIP_WORKER_CONCURRENCY, default 1). */
const CONCURRENCY = Math.max(
  1,
  parseInt(process.env.REPLAY_CLIP_WORKER_CONCURRENCY || '1', 10) || 1,
);
/** Far above any real encode; only a hung ffmpeg gets this far. */
const ENCODE_TIMEOUT_MS = 30 * 60 * 1000;

/**
 * Encodes passthrough replay clips (replay worker process only): reads the
 * stretch of the recording the job names (VP8 chunks + Opus audio) and writes
 * an H.264 High + AAC-LC MP4 to the replay volume, with the encoder from
 * REPLAY_ENCODER.
 */
@Processor(REPLAY_CLIP_ENCODE_QUEUE, {
  concurrency: CONCURRENCY,
  // Encodes take a while: give a busy event loop slack before the job is
  // considered stalled (the lock is renewed every lockDuration / 2).
  lockDuration: 120_000,
})
export class ReplayClipEncodeProcessor extends WorkerHost {
  private readonly logger = new Logger(ReplayClipEncodeProcessor.name);
  private readonly settings = replayEncoderSettings(process.env);

  async process(
    job: Job<ReplayClipEncodeJobData>,
  ): Promise<ReplayClipEncodeResult> {
    const { source, startSeconds, endSeconds, outputPath } = job.data;
    const concatPath = `${outputPath}.ffconcat`;
    await fs.writeFile(concatPath, source.concat);
    const started = Date.now();
    try {
      await runFfmpeg(
        clipEncodeArgs({
          plan: source,
          concatPath,
          startSeconds,
          endSeconds,
          width: source.width,
          height: source.height,
          settings: this.settings,
          outputPath,
        }),
        { timeoutMs: ENCODE_TIMEOUT_MS },
      );
    } catch (error) {
      await fs.rm(outputPath, { force: true });
      throw error;
    } finally {
      await fs.rm(concatPath, { force: true });
    }
    this.logger.log(
      `Encoded clip ${job.parent?.id ?? job.id} (${(endSeconds - startSeconds).toFixed(1)}s, ${source.width}x${source.height}, ${this.settings.encoder}) in ${((Date.now() - started) / 1000).toFixed(1)}s`,
    );
    return { outputPath };
  }
}
