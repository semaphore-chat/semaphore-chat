import { Injectable, Logger } from '@nestjs/common';
import { OnEvent } from '@nestjs/event-emitter';
import {
  CLIP_MESSAGE_CREATE,
  ClipMessageCreateEvent,
  ClipMessageCreateResult,
} from '@/common/events/clip-message.events';
import { MessagePostService } from './posting/message-post.service';
import { targetInvalid } from './posting/post-from-dto';

/**
 * Creates and posts replay-clip messages on behalf of the LiveKit module.
 *
 * The LiveKit module emits CLIP_MESSAGE_CREATE via `EventEmitter2.emitAsync`
 * instead of importing MessagePostService directly, which would re-introduce
 * the MessagesModule -> RoomsModule -> VoicePresenceModule -> LivekitModule ->
 * MessagesModule circular dependency.
 */
@Injectable()
export class ClipMessageListener {
  private readonly logger = new Logger(ClipMessageListener.name);

  constructor(private readonly messagePostService: MessagePostService) {}

  // suppressErrors: false — @OnEvent swallows handler exceptions by default,
  // which would resolve the emitter's emitAsync to [undefined] and turn a
  // create failure into an opaque TypeError. With this, the original
  // exception propagates to the emitting HTTP handler.
  @OnEvent(CLIP_MESSAGE_CREATE, { suppressErrors: false })
  async handleClipMessageCreate(
    event: ClipMessageCreateEvent,
  ): Promise<ClipMessageCreateResult> {
    const to =
      event.destination === 'channel' && event.targetChannelId
        ? { channelId: event.targetChannelId }
        : event.destination === 'dm' && event.targetDirectMessageGroupId
          ? { directMessageGroupId: event.targetDirectMessageGroupId }
          : null;
    if (!to) throw targetInvalid();

    this.logger.log(
      `Creating clip message with file attachment: ${event.fileId}`,
    );
    // Checked, read for its author, broadcast and notified like any other
    // message
    const message = await this.messagePostService.post({
      to,
      by: { userId: event.authorId },
      content: {
        kind: 'readable',
        spans: [
          {
            type: 'PLAINTEXT',
            text: `Replay clip - ${event.durationSeconds}s (${event.sizeMB}MB)`,
          },
        ],
        attachments: [event.fileId],
        pendingAttachments: 0,
      },
      // The server writes the text
      linkPreviews: false,
      clientNonce: event.clientNonce,
    });

    this.logger.log(
      `Posted clip message ${message.id} to ${event.destination}`,
    );

    return { messageId: message.id };
  }
}
