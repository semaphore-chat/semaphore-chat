import { ConflictException, ForbiddenException } from '@nestjs/common';
import { e2ee, ErrorCode } from '@semaphore-chat/shared';

/** The 403 every /e2ee route answers while the setting is off. */
export function e2eeOffException(): ForbiddenException {
  return new ForbiddenException('Encrypted chats are off on this server', {
    description: 'Forbidden',
    errorCode: ErrorCode.E2EE_OFF,
  });
}

/** A 409 with the head the stored list has now. */
export function listConflictException(
  userId: string,
  generation: number,
  head: { generation: number; number: number; hash: e2ee.Hash },
): ConflictException {
  return new ConflictException({
    statusCode: 409,
    message: 'This device list has another head',
    error: 'Conflict',
    errorCode: ErrorCode.CONFLICT,
    userId,
    generation,
    number: head.number,
    head: e2ee.bytesToBase64Url(e2ee.headBytes(head)),
  });
}
