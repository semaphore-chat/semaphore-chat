import { Logger } from '@nestjs/common';
import { Processor, WorkerHost } from '@nestjs/bullmq';
import { Job } from 'bullmq';
import { REPLAY_ROLLOVER_QUEUE } from '@/jobs/jobs.constants';
import { ReplayRolloverJobData } from '@/jobs/jobs.types';
import { getErrorMessage } from '@/common/utils/error.utils';
import { ReplayPassthroughService } from './replay-passthrough.service';

/**
 * Rolls passthrough replay recordings over to a new video chunk (API process).
 * Each step queues the next, so the chain survives restarts and runs on one
 * replica at a time.
 */
@Processor(REPLAY_ROLLOVER_QUEUE, { concurrency: 4 })
export class ReplayRolloverProcessor extends WorkerHost {
  private readonly logger = new Logger(ReplayRolloverProcessor.name);

  constructor(private readonly passthrough: ReplayPassthroughService) {
    super();
  }

  async process(job: Job<ReplayRolloverJobData>): Promise<void> {
    try {
      await this.passthrough.runScheduledRollover(job.data);
    } catch (error) {
      this.logger.warn(
        `Rollover of ${job.data.sessionId} failed: ${getErrorMessage(error)}`,
      );
      // Keep the chain alive: the current chunk still records.
      await this.passthrough.scheduleRollover(
        job.data.sessionId,
        job.data.seq,
        5_000,
      );
    }
  }
}
