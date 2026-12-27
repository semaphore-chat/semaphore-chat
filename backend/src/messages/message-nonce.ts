import {
  BadRequestException,
  ConflictException,
  GoneException,
} from '@nestjs/common';
import { Prisma } from '@prisma/client';
import { ErrorCode } from '@semaphore-chat/shared';
import { isUUID } from 'class-validator';
import { isPrismaError } from '@/common/utils/prisma.utils';
import { MESSAGE_INCLUDE_WITH_REPLY } from './message.mapper';

/** Where a send is going. A nonce only ever refers to one place. */
export interface SendTarget {
  channelId?: string | null;
  directMessageGroupId?: string | null;
  parentMessageId?: string | null;
}

/**
 * True when a write lost the race to another send with the same nonce. An
 * encrypted message's id is its nonce, so for one the primary key counts too.
 */
export function isNonceCollision(error: unknown): boolean {
  if (!isPrismaError(error, 'P2002')) return false;
  const target = error.meta?.target;
  // The shape of `target` depends on the driver, so look for the column in it.
  return (
    JSON.stringify(target ?? error.message).includes('clientNonce') ||
    isMessageIdCollision(error)
  );
}

/** True when a message row with this id is there already. */
export function isMessageIdCollision(error: unknown): boolean {
  if (!isPrismaError(error, 'P2002')) return false;
  const meta = error.meta as {
    modelName?: string;
    target?: unknown;
    driverAdapterError?: { cause?: { constraint?: { fields?: unknown } } };
  };
  const fields =
    meta?.driverAdapterError?.cause?.constraint?.fields ?? meta?.target;
  return meta?.modelName === 'Message' && JSON.stringify(fields) === '["id"]';
}

/**
 * The message an earlier send with this nonce created, if there is one, so a
 * retry gets it instead of a second message. Throws when the retry can't be
 * answered with a message: it's gone, or the nonce was used somewhere else.
 *
 * Callers run this after the guards and before anything that depends on the
 * sender's recent activity: slowmode would otherwise reject a retry because of
 * the very message it's retrying.
 */
export async function findSentMessage(
  db: Pick<Prisma.TransactionClient, 'message' | 'messageNonceTombstone'>,
  authorId: string,
  clientNonce: string | null | undefined,
  target: SendTarget,
) {
  if (!clientNonce) return null;
  // The REST thread route doesn't validate its body against a DTO.
  if (!isUUID(clientNonce)) {
    throw new BadRequestException('clientNonce must be a UUID', {
      description: 'Bad Request',
      errorCode: ErrorCode.VALIDATION_FAILED,
    });
  }

  const gone = () =>
    new GoneException('This message has been deleted', {
      description: 'Gone',
      errorCode: ErrorCode.MESSAGE_DELETED,
    });

  // Read the message first. A delete removes the row and writes the tombstone
  // in one transaction, so a delete that commits between these two reads is
  // seen by the second one. The other order misses it: it saw no tombstone,
  // then found the row already gone, and the caller created the message again.
  const message = await db.message.findUnique({
    where: { authorId_clientNonce: { authorId, clientNonce } },
    include: MESSAGE_INCLUDE_WITH_REPLY,
  });

  const tombstone = await db.messageNonceTombstone.findUnique({
    where: { authorId_clientNonce: { authorId, clientNonce } },
  });
  if (tombstone) throw gone();

  if (!message) return null;

  if (
    message.channelId !== (target.channelId ?? null) ||
    message.directMessageGroupId !== (target.directMessageGroupId ?? null) ||
    message.parentMessageId !== (target.parentMessageId ?? null)
  ) {
    throw new ConflictException(
      'This clientNonce was already used for another message',
      { description: 'Conflict', errorCode: ErrorCode.NONCE_CONFLICT },
    );
  }
  if (message.deletedAt) throw gone();

  return message;
}
