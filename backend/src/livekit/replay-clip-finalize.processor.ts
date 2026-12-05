import { Logger } from '@nestjs/common';
import { Processor, WorkerHost } from '@nestjs/bullmq';
import { Job } from 'bullmq';
import { promises as fs } from 'fs';
import { ServerEvents } from '@semaphore-chat/shared';
import { REPLAY_CLIP_FINALIZE_QUEUE } from '@/jobs/jobs.constants';
import {
  ReplayClipEncodeResult,
  ReplayClipFinalizeJobData,
} from '@/jobs/jobs.types';
import { WebsocketService } from '@/websocket/websocket.service';
import { RoomName } from '@/common/utils/room-name.util';
import { getErrorMessage } from '@/common/utils/error.utils';
import { LivekitReplayService } from './livekit-replay.service';
import { ReplayPassthroughService } from './replay-passthrough.service';
import { ReplayWorkerMetricsService } from './replay-worker-metrics.service';
import { CaptureReplayResponseDto } from './dto/capture-replay.dto';

/**
 * Parent of each passthrough clip encode (API process): runs once the replay
 * worker's encode has finished or failed. Turns the encoded file into a clip
 * (as the composite capture does) and tells the user; a 'download' just hands
 * the file's path back to the waiting request.
 *
 * A clip whose waiting request gave up (replay/capture or replay/stream
 * timed out and told the client it failed) is discarded, not posted. The
 * destination is checked again before posting (ReplayService).
 */
@Processor(REPLAY_CLIP_FINALIZE_QUEUE, { concurrency: 2 })
export class ReplayClipFinalizeProcessor extends WorkerHost {
  private readonly logger = new Logger(ReplayClipFinalizeProcessor.name);

  constructor(
    private readonly livekitReplayService: LivekitReplayService,
    private readonly passthrough: ReplayPassthroughService,
    private readonly websocketService: WebsocketService,
    private readonly metrics: ReplayWorkerMetricsService,
  ) {
    super();
  }

  async process(
    job: Job<ReplayClipFinalizeJobData>,
  ): Promise<CaptureReplayResponseDto | ReplayClipEncodeResult> {
    try {
      return await this.finalize(job);
    } finally {
      await this.passthrough.releaseClip(job.id!, job.data);
    }
  }

  private async finalize(
    job: Job<ReplayClipFinalizeJobData>,
  ): Promise<CaptureReplayResponseDto | ReplayClipEncodeResult> {
    const values = await job.getChildrenValues<ReplayClipEncodeResult>();
    const encoded = Object.values(values)[0];
    const failure = encoded
      ? undefined
      : Object.values(await job.getIgnoredChildrenFailures())[0];
    this.metrics.recordEncode(encoded, failure);
    if (!(await this.passthrough.claimClipOutcome(job.id!))) {
      if (encoded) await fs.rm(encoded.outputPath, { force: true });
      this.logger.log(`Clip ${job.id} discarded: its request gave up on it`);
      throw new Error('the request waiting for this clip gave up on it');
    }
    if (!encoded) {
      const reason = failure ?? 'the encode failed';
      this.logger.warn(`Clip ${job.id} was not encoded: ${reason}`);
      return this.fail(job, 'The clip could not be encoded. Please try again.');
    }
    if (job.data.destination === 'download') {
      return encoded;
    }
    let clip: CaptureReplayResponseDto;
    let notPosted: string | undefined;
    try {
      ({ clip, notPosted } =
        await this.livekitReplayService.finalizePassthroughClip(
          job.data,
          encoded.outputPath,
        ));
    } catch (error) {
      this.logger.warn(
        `Clip ${job.id} could not be saved: ${getErrorMessage(error)}`,
      );
      return this.fail(job, getErrorMessage(error));
    }
    if (notPosted) {
      // Saved, but the destination refused it since it was queued
      this.websocketService.sendToRoom(
        RoomName.user(job.data.userId),
        ServerEvents.REPLAY_CLIP_FAILED,
        {
          jobId: job.id!,
          error: `Your clip was saved to your library but not posted: ${notPosted}`,
        },
      );
      return clip;
    }
    this.websocketService.sendToRoom(
      RoomName.user(job.data.userId),
      ServerEvents.REPLAY_CLIP_READY,
      { ...clip, jobId: job.id!, messageId: clip.messageId ?? null },
    );
    return clip;
  }

  private fail(job: Job<ReplayClipFinalizeJobData>, message: string): never {
    if (job.data.destination !== 'download') {
      this.websocketService.sendToRoom(
        RoomName.user(job.data.userId),
        ServerEvents.REPLAY_CLIP_FAILED,
        { jobId: job.id!, error: message },
      );
    }
    throw new Error(message);
  }
}
