import { Processor, WorkerHost } from '@nestjs/bullmq';
import { Job } from 'bullmq';
import { REPLAY_CLIP_FINALIZE_QUEUE } from '@/jobs/jobs.constants';
import {
  ReplayClipEncodeResult,
  ReplayClipFinalizeJobData,
} from '@/jobs/jobs.types';
import { ReplayPassthroughService } from './replay-passthrough.service';
import { ReplayWorkerMetricsService } from './replay-worker-metrics.service';
import { ReplayClipOutcomeService } from './replay-clip-outcome.service';
import { CaptureReplayResponseDto } from './dto/capture-replay.dto';

/**
 * Parent of each passthrough clip encode (API process, VP8 recordings):
 * runs once the replay worker's encode has finished or failed, and finishes
 * the clip (ReplayClipOutcomeService).
 */
@Processor(REPLAY_CLIP_FINALIZE_QUEUE, { concurrency: 2 })
export class ReplayClipFinalizeProcessor extends WorkerHost {
  constructor(
    private readonly passthrough: ReplayPassthroughService,
    private readonly outcome: ReplayClipOutcomeService,
    private readonly metrics: ReplayWorkerMetricsService,
  ) {
    super();
  }

  async process(
    job: Job<ReplayClipFinalizeJobData>,
  ): Promise<CaptureReplayResponseDto | ReplayClipEncodeResult> {
    try {
      const values = await job.getChildrenValues<ReplayClipEncodeResult>();
      const encoded = Object.values(values)[0];
      const failure = encoded
        ? undefined
        : Object.values(await job.getIgnoredChildrenFailures())[0];
      this.metrics.recordEncode(encoded, failure);
      return await this.outcome.finish({
        jobId: job.id!,
        data: job.data,
        made: encoded,
        failure: failure ?? 'the encode failed',
        failedMessage: 'The clip could not be encoded. Please try again.',
      });
    } finally {
      await this.passthrough.releaseClip(job.id!, job.data);
    }
  }
}
