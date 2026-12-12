import { BadRequestException } from '@nestjs/common';
import {
  ErrorCode,
  MAX_MESSAGE_LENGTH,
  MessageLengthSpan,
  messageTextLength,
} from '@semaphore-chat/shared';

/** The 400 body for a message over the shared limit. */
export const MESSAGE_TOO_LONG_MESSAGE = `Message is too long (max ${MAX_MESSAGE_LENGTH} characters)`;

/**
 * Refuses a message whose spans produce more than {@link MAX_MESSAGE_LENGTH}
 * Unicode code points of text. Every path that writes message text calls this
 * with the spans it is about to persist: REST create, DM create, the send
 * gateways, thread replies, edits and webhooks.
 */
export function assertMessageLength(spans: readonly MessageLengthSpan[]): void {
  if (messageTextLength(spans) > MAX_MESSAGE_LENGTH) {
    throw new BadRequestException(MESSAGE_TOO_LONG_MESSAGE, {
      description: 'Bad Request',
      errorCode: ErrorCode.MESSAGE_TOO_LONG,
    });
  }
}
