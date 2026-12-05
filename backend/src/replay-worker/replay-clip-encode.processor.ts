import { Inject, Logger } from '@nestjs/common';
import { Processor, WorkerHost } from '@nestjs/bullmq';
import { Job } from 'bullmq';
import { promises as fs } from 'fs';
import { REPLAY_CLIP_ENCODE_QUEUE } from '@/jobs/jobs.constants';
import {
  ReplayClipEncodeJobData,
  ReplayClipEncodeResult,
} from '@/jobs/jobs.types';
import { clipEncodeArgs, encodeFailureMessage } from '@/livekit/replay-media';
import { runFfmpeg } from '@/livekit/ffmpeg-exec';
import type { ReplayEncoderSettings } from '@/livekit/replay-recording.config';
import { getErrorMessage } from '@/common/utils/error.utils';
import type { PreparedEncoder } from './encoder-check';
import { REPLAY_WORKER_ENCODER } from './replay-worker.constants';

/** Clips encoded at once by one worker process (REPLAY_CLIP_WORKER_CONCURRENCY, default 1). */
const CONCURRENCY = Math.max(
  1,
  parseInt(process.env.REPLAY_CLIP_WORKER_CONCURRENCY || '1', 10) || 1,
);
/** Far above any real encode; only a hung ffmpeg gets this far. */
const ENCODE_TIMEOUT_MS = 30 * 60 * 1000;

/**
 * Encodes passthrough replay clips (replay worker process only): reads the
 * stretch of the recording the job names (the recorder's VP8/Opus chunks) and writes
 * an H.264 High + AAC-LC MP4 to the replay volume, with the encoder from
 * REPLAY_ENCODER. A clip a hardware encoder fails on (a GPU reset, the
 * driver's session limit) is encoded again with libx264 unless
 * REPLAY_ENCODER_FALLBACK=false.
 */
@Processor(REPLAY_CLIP_ENCODE_QUEUE, {
  concurrency: CONCURRENCY,
  // Encodes take a while: give a busy event loop slack before the job is
  // considered stalled (the lock is renewed every lockDuration / 2).
  lockDuration: 120_000,
})
export class ReplayClipEncodeProcessor extends WorkerHost {
  private readonly logger = new Logger(ReplayClipEncodeProcessor.name);
  private readonly settings: ReplayEncoderSettings;

  constructor(@Inject(REPLAY_WORKER_ENCODER) encoder: PreparedEncoder) {
    super();
    this.settings = encoder.settings;
  }

  async process(
    job: Job<ReplayClipEncodeJobData>,
  ): Promise<ReplayClipEncodeResult> {
    const { source, startSeconds, endSeconds, outputPath } = job.data;
    const clipId = job.parent?.id ?? job.id;
    const concatPath = `${outputPath}.ffconcat`;
    await fs.writeFile(concatPath, source.concat);
    const started = Date.now();
    let settings = this.settings;
    let fallback = false;
    try {
      try {
        await this.encode(job.data, concatPath, settings);
      } catch (error) {
        if (settings.encoder === 'libx264' || !settings.fallback) throw error;
        this.logger.warn(
          `Clip ${clipId}: ${settings.encoder} failed (${getErrorMessage(error).slice(-300)}); encoding it with libx264`,
        );
        settings = { ...settings, encoder: 'libx264' };
        fallback = true;
        await this.encode(job.data, concatPath, settings);
      }
    } catch (error) {
      await fs.rm(outputPath, { force: true });
      // The API sees only the message: name the configured encoder in it
      throw new Error(
        encodeFailureMessage(this.settings.encoder, getErrorMessage(error)),
        { cause: error },
      );
    } finally {
      await fs.rm(concatPath, { force: true });
    }
    this.logger.log(
      `Encoded clip ${clipId} (${(endSeconds - startSeconds).toFixed(1)}s, ${source.width}x${source.height}, ${settings.encoder}${fallback ? ' after a fallback' : ''}) in ${((Date.now() - started) / 1000).toFixed(1)}s`,
    );
    // The configured encoder; `fallback` says libx264 made this clip instead
    return { outputPath, encoder: this.settings.encoder, fallback };
  }

  private async encode(
    data: ReplayClipEncodeJobData,
    concatPath: string,
    settings: ReplayEncoderSettings,
  ): Promise<void> {
    await fs.rm(data.outputPath, { force: true });
    await runFfmpeg(
      clipEncodeArgs({
        plan: data.source,
        concatPath,
        startSeconds: data.startSeconds,
        endSeconds: data.endSeconds,
        settings,
        outputPath: data.outputPath,
      }),
      { timeoutMs: ENCODE_TIMEOUT_MS },
    );
  }
}
