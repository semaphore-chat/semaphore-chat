import {
  BadRequestException,
  ConflictException,
  ForbiddenException,
  HttpException,
  HttpStatus,
} from '@nestjs/common';
import { ErrorCode } from '@semaphore-chat/shared';
import { DmEncryptionDto } from './e2ee-records.dto';

/** Refuses readable content in a chat that is encrypted. */
export function chatEncryptedException(): ForbiddenException {
  return new ForbiddenException(
    'This chat is encrypted. Update Semaphore Chat to write here.',
    { description: 'Forbidden', errorCode: ErrorCode.CHAT_ENCRYPTED },
  );
}

/** Refuses sealed content in a chat that was never encrypted. */
export function chatNotEncryptedException(): ForbiddenException {
  return new ForbiddenException('This chat is not encrypted', {
    description: 'Forbidden',
    errorCode: ErrorCode.CHAT_NOT_ENCRYPTED,
  });
}

/** Someone in the DM can't take part yet; `userIds` says who. */
export function peopleNotReadyException(userIds: string[]): ConflictException {
  return new ConflictException({
    statusCode: 409,
    message: 'Not everyone in this chat can use encryption yet',
    error: 'Conflict',
    errorCode: ErrorCode.E2EE_PEOPLE_NOT_READY,
    userIds,
  });
}

/** The DM's records went on differently; carries all of them and their times. */
export function changeStaleException({
  records,
  times,
}: DmEncryptionDto): ConflictException {
  return new ConflictException({
    statusCode: 409,
    message: 'This chat has other records',
    error: 'Conflict',
    errorCode: ErrorCode.E2EE_CHANGE_STALE,
    records,
    times,
  });
}

/** A record signed by a device on no list; carries the records stored. */
export function signerUnknownException({
  records,
  times,
}: DmEncryptionDto): ConflictException {
  return new ConflictException({
    statusCode: 409,
    message: 'A record is signed by a device on no list',
    error: 'Conflict',
    errorCode: ErrorCode.E2EE_SIGNER_UNKNOWN,
    records,
    times,
  });
}

/** The DM has the most records of this kind the server keeps. */
export function changesFullException(): ConflictException {
  return new ConflictException({
    statusCode: 409,
    message: 'This chat has too many encryption changes',
    error: 'Conflict',
    errorCode: ErrorCode.E2EE_CHANGES_FULL,
  });
}

export function tooManyChangesException(): HttpException {
  return new HttpException(
    {
      statusCode: HttpStatus.TOO_MANY_REQUESTS,
      message: 'Too many encryption changes in this chat today',
      error: 'Too Many Requests',
      errorCode: ErrorCode.E2EE_CHANGE_LIMIT,
    },
    HttpStatus.TOO_MANY_REQUESTS,
  );
}

/** The session isn't the device the caller's record or message is from. */
export function sessionNotOnDeviceException(): BadRequestException {
  return new BadRequestException(
    'The session does not stand on a device of the caller list',
    {
      description: 'Bad Request',
      errorCode: ErrorCode.E2EE_SESSION_NOT_ON_DEVICE,
    },
  );
}

/** Refuses an edit of an encrypted message. */
export function sealedEditException(): ForbiddenException {
  return new ForbiddenException("Encrypted messages can't be edited.", {
    description: 'Forbidden',
    errorCode: ErrorCode.CHAT_ENCRYPTED,
  });
}

/** Refuses a sealed edit of a readable message. */
export function sealedEditOnReadableException(): ForbiddenException {
  return new ForbiddenException('This message is not encrypted', {
    description: 'Forbidden',
    errorCode: ErrorCode.CHAT_NOT_ENCRYPTED,
  });
}

/** A sealed edit names another revision than the stored one; carries both. */
export function revisionStaleException(
  sealed: string,
  revision: number,
): ConflictException {
  return new ConflictException({
    statusCode: 409,
    message: 'This encrypted message has another revision',
    error: 'Conflict',
    errorCode: ErrorCode.E2EE_REVISION_STALE,
    sealed,
    revision,
  });
}

/** A sealed reaction names another revision than the stored set; carries it. */
export function sealedReactionRevisionStaleException(
  sealed: string | null,
  revision: number,
): ConflictException {
  return new ConflictException({
    statusCode: 409,
    message: 'This encrypted reaction has another revision',
    error: 'Conflict',
    errorCode: ErrorCode.E2EE_REVISION_STALE,
    sealed,
    revision,
  });
}
