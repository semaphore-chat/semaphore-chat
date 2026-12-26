import { PayloadTooLargeException } from '@nestjs/common';
import { ErrorCode } from '@semaphore-chat/shared';

/** The answer to an upload over the size limit or the user's quota. */
export function uploadRefused(message: string): PayloadTooLargeException {
  return new PayloadTooLargeException(message, {
    description: 'Payload Too Large',
    errorCode: ErrorCode.STORAGE_QUOTA_EXCEEDED,
  });
}
