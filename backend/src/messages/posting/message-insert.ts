import type { Prisma } from '@prisma/client';
import type { MessageDto } from '../dto/message-response.dto';
import { MESSAGE_INCLUDE_WITH_REPLY, toMessageDto } from '../message.mapper';
import type { NewMessageRow } from './post.types';

/**
 * Writes a new message with its spans and attachments, in the order given.
 * A caller attaching files does it in a transaction and then calls
 * `assertFilesStillLive`, after everything else it writes.
 */
export async function insertMessage(
  tx: Prisma.TransactionClient,
  { spans, attachments, ...data }: NewMessageRow,
): Promise<MessageDto> {
  const message = await tx.message.create({
    data: {
      ...data,
      spans: { create: spans.map((span, i) => ({ position: i, ...span })) },
      ...(attachments.length > 0
        ? {
            attachments: {
              create: attachments.map((fileId, i) => ({
                fileId,
                position: i,
              })),
            },
          }
        : {}),
    },
    include: MESSAGE_INCLUDE_WITH_REPLY,
  });
  return toMessageDto(message);
}

/**
 * What a new reply does to its thread: one more reply on the parent, and the
 * replier subscribed. `parentAuthorId` is the parent's author when that is
 * someone else who still exists.
 */
export async function addToThread(
  tx: Prisma.TransactionClient,
  {
    parentMessageId,
    authorId,
    parentAuthorId,
  }: {
    parentMessageId: string;
    authorId: string;
    parentAuthorId: string | null;
  },
): Promise<void> {
  // Update parent message's reply count and lastReplyAt
  const { replyCount } = await tx.message.update({
    where: { id: parentMessageId },
    data: {
      replyCount: { increment: 1 },
      lastReplyAt: new Date(),
    },
    select: { replyCount: true },
  });

  // The first reply subscribes the parent's author, who may have followed
  // the thread already (or be doing so right now). Deleting every reply
  // brings the count back to zero, so an author who left is subscribed
  // again by the next one.
  if (parentAuthorId && replyCount === 1) {
    await tx.threadSubscriber.createMany({
      data: [{ userId: parentAuthorId, parentMessageId }],
      skipDuplicates: true,
    });
  }

  // Auto-subscribe the replier to the thread (upsert to avoid duplicates)
  await tx.threadSubscriber.upsert({
    where: {
      userId_parentMessageId: {
        userId: authorId,
        parentMessageId,
      },
    },
    create: {
      userId: authorId,
      parentMessageId,
    },
    update: {}, // No update needed if already subscribed
  });
}
