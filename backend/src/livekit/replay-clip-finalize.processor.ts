import { Logger } from '@nestjs/common';
import { Processor, WorkerHost } from '@nestjs/bullmq';
import { Job } from 'bullmq';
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
import { CaptureReplayResponseDto } from './dto/capture-replay.dto';

/**
 * Parent of each passthrough clip encode (API process): runs once the replay
 * worker's encode has finished or failed. Turns the encoded file into a clip
 * (as the composite capture does) and tells the user; a 'download' just hands
 * the file's path back to the waiting request.
 */
@Processor(REPLAY_CLIP_FINALIZE_QUEUE, { concurrency: 2 })
export class ReplayClipFinalizeProcessor extends WorkerHost {
  private readonly logger = new Logger(ReplayClipFinalizeProcessor.name);

  constructor(
    private readonly livekitReplayService: LivekitReplayService,
    private readonly websocketService: WebsocketService,
  ) {
    super();
  }

  async process(
    job: Job<ReplayClipFinalizeJobData>,
  ): Promise<CaptureReplayResponseDto | ReplayClipEncodeResult> {
    const values = await job.getChildrenValues<ReplayClipEncodeResult>();
    const encoded = Object.values(values)[0];
    if (!encoded) {
      const failures = await job.getIgnoredChildrenFailures();
      const reason = Object.values(failures)[0] ?? 'the encode failed';
      this.logger.warn(`Clip ${job.id} was not encoded: ${reason}`);
      return this.fail(job, 'The clip could not be encoded. Please try again.');
    }
    if (job.data.destination === 'download') {
      return encoded;
    }
    let clip: CaptureReplayResponseDto;
    try {
      clip = await this.livekitReplayService.finalizePassthroughClip(
        job.data,
        encoded.outputPath,
      );
    } catch (error) {
      this.logger.warn(
        `Clip ${job.id} could not be saved: ${getErrorMessage(error)}`,
      );
      return this.fail(job, getErrorMessage(error));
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
