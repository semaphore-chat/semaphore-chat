import { Injectable, Logger } from '@nestjs/common';
import { promises as fs } from 'fs';
import { ServerEvents } from '@semaphore-chat/shared';
import {
  ReplayClipEncodeResult,
  ReplayClipFinalizeJobData,
} from '@/jobs/jobs.types';
import { WebsocketService } from '@/websocket/websocket.service';
import { RoomName } from '@/common/utils/room-name.util';
import { getErrorMessage } from '@/common/utils/error.utils';
import { LivekitReplayService } from './livekit-replay.service';
import { ReplayPassthroughService } from './replay-passthrough.service';
import { CaptureReplayResponseDto } from './dto/capture-replay.dto';

/**
 * The end of every passthrough clip, however its MP4 was made (encoded by
 * the replay worker, ReplayClipFinalizeProcessor; or copied in the API,
 * ReplayClipCopyProcessor): turn the file into a clip (as the composite
 * capture does) and tell the user; a 'download' just hands the file's path
 * back to the waiting request.
 *
 * A clip whose waiting request gave up (replay/capture or replay/stream
 * timed out and told the client it failed) is discarded, not posted. The
 * destination is checked again before posting (LivekitReplayService).
 */
@Injectable()
export class ReplayClipOutcomeService {
  private readonly logger = new Logger(ReplayClipOutcomeService.name);

  constructor(
    private readonly livekitReplayService: LivekitReplayService,
    private readonly passthrough: ReplayPassthroughService,
    private readonly websocketService: WebsocketService,
  ) {}

  /**
   * Finish clip `jobId`: `made` is its MP4, or undefined when making it
   * failed (`failure` says why). Returns what the waiting request gets;
   * throws (after telling the user) when the clip failed.
   */
  async finish(params: {
    jobId: string;
    data: ReplayClipFinalizeJobData;
    made: ReplayClipEncodeResult | undefined;
    failure?: string;
    /** What the user is told when making it failed */
    failedMessage: string;
  }): Promise<CaptureReplayResponseDto | ReplayClipEncodeResult> {
    const { jobId, data, made } = params;
    if (!(await this.passthrough.claimClipOutcome(jobId))) {
      if (made) await fs.rm(made.outputPath, { force: true });
      this.logger.log(`Clip ${jobId} discarded: its request gave up on it`);
      throw new Error('the request waiting for this clip gave up on it');
    }
    if (!made) {
      this.logger.warn(
        `Clip ${jobId} was not made: ${params.failure ?? 'unknown failure'}`,
      );
      return this.fail(jobId, data, params.failedMessage);
    }
    if (data.destination === 'download') {
      return made;
    }
    let clip: CaptureReplayResponseDto;
    let notPosted: string | undefined;
    try {
      ({ clip, notPosted } =
        await this.livekitReplayService.finalizePassthroughClip(
          data,
          made.outputPath,
        ));
    } catch (error) {
      this.logger.warn(
        `Clip ${jobId} could not be saved: ${getErrorMessage(error)}`,
      );
      return this.fail(jobId, data, getErrorMessage(error));
    }
    if (notPosted) {
      // Saved, but the destination refused it since it was queued
      this.websocketService.sendToRoom(
        RoomName.user(data.userId),
        ServerEvents.REPLAY_CLIP_FAILED,
        {
          jobId,
          error: `Your clip was saved to your library but not posted: ${notPosted}`,
        },
      );
      return clip;
    }
    this.websocketService.sendToRoom(
      RoomName.user(data.userId),
      ServerEvents.REPLAY_CLIP_READY,
      { ...clip, jobId, messageId: clip.messageId ?? null },
    );
    return clip;
  }

  private fail(
    jobId: string,
    data: ReplayClipFinalizeJobData,
    message: string,
  ): never {
    if (data.destination !== 'download') {
      this.websocketService.sendToRoom(
        RoomName.user(data.userId),
        ServerEvents.REPLAY_CLIP_FAILED,
        { jobId, error: message },
      );
    }
    throw new Error(message);
  }
}
