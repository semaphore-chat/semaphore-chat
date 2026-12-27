import { ConflictException, ForbiddenException } from '@nestjs/common';
import { e2ee, ErrorCode } from '@semaphore-chat/shared';

/** The 403 of a /e2ee route while the setting is off. */
export function e2eeOffException(): ForbiddenException {
  return new ForbiddenException('Encrypted chats are off on this server', {
    description: 'Forbidden',
    errorCode: ErrorCode.E2EE_OFF,
  });
}

/** A 409 with the current heads and record number of a DM. */
export function keyStaleException(
  heads: ReadonlyArray<{ userId: string; head: e2ee.Head }>,
  recordNumber: number,
): ConflictException {
  return new ConflictException({
    statusCode: 409,
    message: 'This sending key names older heads or record',
    error: 'Conflict',
    errorCode: ErrorCode.E2EE_KEY_STALE,
    heads: heads.map((item) => ({
      userId: item.userId,
      head: e2ee.bytesToBase64Url(e2ee.headBytes(item.head)),
    })),
    recordNumber,
  });
}

/** A 409 when a person already has the most lists the server keeps. */
export function listsFullException(): ConflictException {
  return new ConflictException({
    statusCode: 409,
    message: 'This person has too many device lists',
    error: 'Conflict',
    errorCode: ErrorCode.E2EE_LISTS_FULL,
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
