import { Logger } from '@nestjs/common';
import { Processor, WorkerHost } from '@nestjs/bullmq';
import { Job } from 'bullmq';
import { REPLAY_CLIP_QUEUE } from '@/jobs/jobs.constants';
import {
  ReplayClipCopyJobData,
  ReplayClipEncodeResult,
} from '@/jobs/jobs.types';
import { getErrorMessage } from '@/common/utils/error.utils';
import { ReplayPassthroughService } from './replay-passthrough.service';
import { ReplayClipOutcomeService } from './replay-clip-outcome.service';
import { CaptureReplayResponseDto } from './dto/capture-replay.dto';

/**
 * A passthrough clip of an H.264 recording (API process, no replay worker):
 * the chunks stream-copied into an MP4 (seconds, no encode), then finished
 * like an encoded clip (ReplayClipOutcomeService).
 */
@Processor(REPLAY_CLIP_QUEUE, { concurrency: 2 })
export class ReplayClipCopyProcessor extends WorkerHost {
  private readonly logger = new Logger(ReplayClipCopyProcessor.name);

  constructor(
    private readonly passthrough: ReplayPassthroughService,
    private readonly outcome: ReplayClipOutcomeService,
  ) {
    super();
  }

  async process(
    job: Job<ReplayClipCopyJobData>,
  ): Promise<CaptureReplayResponseDto | ReplayClipEncodeResult> {
    const { copy, finalize } = job.data;
    try {
      let made: ReplayClipEncodeResult | undefined;
      let failure: string | undefined;
      try {
        made = await this.passthrough.copyClip(copy, job.id!);
      } catch (error) {
        failure = getErrorMessage(error);
        this.logger.warn(`Clip ${job.id} could not be copied: ${failure}`);
      }
      return await this.outcome.finish({
        jobId: job.id!,
        data: finalize,
        made,
        failure,
        failedMessage: 'The clip could not be made. Please try again.',
      });
    } finally {
      await this.passthrough.releaseClip(job.id!, finalize);
    }
  }
}
