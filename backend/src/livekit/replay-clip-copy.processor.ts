import { Logger } from '@nestjs/common';
import { Processor, WorkerHost } from '@nestjs/bullmq';
import { Job } from 'bullmq';
import { REPLAY_CLIP_QUEUE } from '@/jobs/jobs.constants';
import { ReplayClipCopyJobData, ReplayClipCopyResult } from '@/jobs/jobs.types';
import { getErrorMessage } from '@/common/utils/error.utils';
import { ReplayPassthroughService } from './replay-passthrough.service';
import { ReplayClipOutcomeService } from './replay-clip-outcome.service';
import { CaptureReplayResponseDto } from './dto/capture-replay.dto';

/**
 * A replay clip (API process): the chunks stream-copied into an MP4
 * (seconds, no encode), then finished by ReplayClipOutcomeService.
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
  ): Promise<CaptureReplayResponseDto | ReplayClipCopyResult> {
    const { copy, finalize } = job.data;
    let retried = false;
    const endRun = await this.passthrough.holdClipRun(finalize);
    try {
      let made: ReplayClipCopyResult | undefined;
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
    } catch (error) {
      // A job that will run again still needs the snapshot's files
      retried = job.attemptsMade + 1 < (job.opts?.attempts ?? 1);
      throw error;
    } finally {
      await endRun();
      if (!retried) await this.passthrough.releaseClip(job.id!, finalize);
    }
  }
}
