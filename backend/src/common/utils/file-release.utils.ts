import { ForbiddenException } from '@nestjs/common';
import { Prisma, ResourceType } from '@prisma/client';
import { ErrorCode } from '@semaphore-chat/shared';
import { isPrismaError } from '@/common/utils/prisma.utils';
import type { DatabaseService } from '@/database/database.service';
import { fileNotAttachableException } from './attachable-files.utils';

/*
 * Lock order: Community, Channel, User, Membership, Message (thread parents
 * before replies), then the rest (File); each set in id order.
 */

/** For transactions that delete everything in a channel, community or account. */
export const BULK_DELETE_TRANSACTION = { timeout: 30_000, maxWait: 10_000 };

/**
 * For posting a message: a send queued behind a bulk delete outlasts it, not
 * Prisma's 2 s / 5 s defaults. READ COMMITTED: what a post reads after waiting
 * for a lock includes what the lock's holder wrote.
 */
export const POST_TRANSACTION = {
  timeout: 30_000,
  maxWait: 10_000,
  isolationLevel: Prisma.TransactionIsolationLevel.ReadCommitted,
};

/** How many messages one transaction of deleteChannelMessages removes. */
export const DELETE_BATCH = 1000;

/** Postgres aborted one of two transactions waiting for each other. */
export function isDeadlock(error: unknown): boolean {
  return (
    isPrismaError(error, 'P2034') ||
    (error instanceof Error && /40P01|deadlock detected/i.test(error.message))
  );
}

/**
 * Deletes a channel's messages, DELETE_BATCH at a time, each batch in its own
 * short transaction: the Channel row is never locked, and the uploaders' User
 * rows only for their batch, so others aren't held up.
 *
 * It is the first part of deleting the channel: check that it may be deleted
 * before calling it, and remove what arrived meanwhile in the transaction that
 * deletes the channel. If the process stops in between, the channel stays with
 * fewer messages (reply counts may then be too high), and deleting it again
 * finishes the job.
 */
export async function deleteChannelMessages(
  db: Pick<DatabaseService, '$transaction'>,
  channelId: string,
): Promise<void> {
  // Replies first, so that a long thread doesn't go in one batch with its
  // parent
  for (const where of [
    { channelId, parentMessageId: { not: null } },
    { channelId },
  ]) {
    const batch = () =>
      db.$transaction(async (tx) => {
        const rows = await tx.message.findMany({
          where,
          select: { id: true },
          orderBy: { sentAt: 'asc' },
          take: DELETE_BATCH,
        });
        if (rows.length === 0) return 0;
        const ids = rows.map((row) => row.id);
        // With the replies of those picked, also ones that just arrived
        const doomed = Prisma.sql`(m."id" = ANY(${ids}) OR m."parentMessageId" = ANY(${ids}))`;
        await lockForDelete(tx, doomed);
        await releaseMessageFiles(tx, doomed);
        await tx.$executeRaw`DELETE FROM "Message" m WHERE ${doomed}`;
        return rows.length;
      }, BULK_DELETE_TRANSACTION);
    let picked: number;
    do {
      try {
        picked = await batch();
      } catch (error) {
        // Quoting messages are written to as well, in no set order
        if (!isDeadlock(error)) throw error;
        picked = await batch();
      }
    } while (picked === DELETE_BATCH);
  }
}

/**
 * Locks what deleting the messages picked by `doomed` (SQL over `"Message" m`)
 * writes to. Call it first in the transaction: an upload, reply or attach for
 * one of those messages then waits for the delete.
 *
 * The users are those whose storage use changes. `withAuthors` adds the
 * messages' authors, whose rows the delete of a single message references.
 * `lockChannels` and `lockMemberships` run before and after the users.
 */
export async function lockForDelete(
  tx: Prisma.TransactionClient,
  doomed: Prisma.Sql,
  options: {
    withAuthors?: boolean;
    /** Lock the Channel and Membership rows that are deleted too. */
    lockChannels?: () => Promise<unknown>;
    lockMemberships?: () => Promise<unknown>;
    /** Community whose own files are released too. */
    communityId?: string;
    /** The thread parent of a doomed reply, whose counters change. */
    parentOfMessageId?: string;
  } = {},
): Promise<void> {
  const { withAuthors, communityId, parentOfMessageId } = options;
  const authors = withAuthors
    ? Prisma.sql`UNION SELECT m."authorId" FROM "Message" m WHERE ${doomed}`
    : Prisma.empty;
  const community = communityId
    ? Prisma.sql`UNION SELECT c."uploadedById" FROM "File" c WHERE c."fileCommunityId" = ${communityId}`
    : Prisma.empty;
  await options.lockChannels?.();
  // NO KEY UPDATE: sends and reactions by these users don't wait
  await tx.$queryRaw`
    SELECT "id" FROM "User" WHERE "id" IN (
      SELECT f."uploadedById" FROM "File" f
        JOIN "Message" m ON m."id" = f."fileMessageId"
        WHERE ${doomed}
      UNION
      SELECT f."uploadedById" FROM "MessageAttachment" a
        JOIN "Message" m ON m."id" = a."messageId"
        JOIN "File" f ON f."id" = a."fileId"
        WHERE ${doomed}
      ${authors}
      ${community}
    )
    ORDER BY "id" FOR NO KEY UPDATE`;
  await options.lockMemberships?.();
  if (parentOfMessageId) {
    await tx.$queryRaw`
      SELECT "id" FROM "Message" WHERE "id" = (
        SELECT "parentMessageId" FROM "Message" WHERE "id" = ${parentOfMessageId}
      ) FOR NO KEY UPDATE`;
  }
  // Counted, so a large channel's ids aren't sent to the application
  await tx.$queryRaw`
    SELECT count(*)::int FROM (
      SELECT 1 FROM "Message" m WHERE ${doomed}
      ORDER BY (m."parentMessageId" IS NOT NULL), m."id"
      FOR UPDATE
    ) locked`;
}

/**
 * Before an edit: locks the message, and its author first when the edit takes
 * files off it (their storage use changes).
 */
export async function lockForEdit(
  tx: Prisma.TransactionClient,
  messageId: string,
  releasesFiles: boolean,
): Promise<void> {
  if (releasesFiles) {
    await tx.$queryRaw`
      SELECT "id" FROM "User" WHERE "id" = (
        SELECT "authorId" FROM "Message" WHERE "id" = ${messageId}
      ) FOR NO KEY UPDATE`;
  }
  await tx.$queryRaw`
    SELECT "id" FROM "Message" WHERE "id" = ${messageId} FOR NO KEY UPDATE`;
}

/**
 * Call after a sealed post inserted its attachment rows, in the same
 * transaction: locks the files, then fails unless each is still the poster's
 * own unattached encrypted attachment. Marks why the message carries them.
 */
export async function assertSealedAttachmentsLive(
  tx: Prisma.TransactionClient,
  messageId: string,
  authorId: string,
  fileIds: string[],
): Promise<void> {
  const unique = [...new Set(fileIds)];
  if (unique.length === 0) return;
  await tx.$queryRaw`
    SELECT count(*)::int FROM (
      SELECT 1 FROM "File" f
      WHERE f."id" IN (${Prisma.join(unique)})
      ORDER BY f."id" FOR NO KEY UPDATE
    ) locked`;
  const rows = await tx.$queryRaw<{ count: number }[]>`
    SELECT count(*)::int AS count FROM "File" f
    WHERE f."id" IN (${Prisma.join(unique)})
      AND f."deletedAt" IS NULL
      AND f."uploadedById" = ${authorId}
      AND f."resourceType" = ${ResourceType.ENCRYPTED_ATTACHMENT}::"ResourceType"
      AND f."fileMessageId" IS NULL
      AND NOT EXISTS (
        SELECT 1 FROM "MessageAttachment" a
        WHERE a."fileId" = f."id" AND a."messageId" <> ${messageId}
      )`;
  if (rows[0]?.count !== unique.length) {
    throw fileNotAttachableException();
  }
  await tx.file.updateMany({
    where: { id: { in: unique } },
    data: { fileMessageId: messageId },
  });
}

/**
 * Call after attaching files, in the same transaction: locks them and fails if
 * one was released meanwhile (its last message was being deleted).
 */
export async function assertFilesStillLive(
  tx: Prisma.TransactionClient,
  fileIds: string[],
): Promise<void> {
  const unique = [...new Set(fileIds)];
  const live = await tx.$queryRaw<{ id: string }[]>`
    SELECT "id" FROM "File"
    WHERE "id" IN (${Prisma.join(unique)}) AND "deletedAt" IS NULL
    ORDER BY "id" FOR SHARE`;
  if (live.length !== unique.length) {
    throw new ForbiddenException('You can only attach files you uploaded', {
      description: 'Forbidden',
      errorCode: ErrorCode.FILE_NOT_OWNED,
    });
  }
}

/**
 * Locks the files matching `condition` (SQL over `"File" f`). A separate
 * statement from the release, so that the release sees an attachment committed
 * while this waited for it.
 */
async function lockFiles(
  tx: Prisma.TransactionClient,
  condition: Prisma.Sql,
): Promise<void> {
  await tx.$queryRaw`
    SELECT count(*)::int FROM (
      SELECT 1 FROM "File" f WHERE ${condition}
      ORDER BY f."id" FOR NO KEY UPDATE
    ) locked`;
}

/**
 * Soft-deletes the files matching `condition` (SQL over `"File" f`) and gives
 * their uploaders the storage back. The clean-up job (FileService) then
 * removes the stored objects. One statement, so it stays quick for a whole
 * community.
 */
export async function softDeleteFiles(
  tx: Prisma.TransactionClient,
  condition: Prisma.Sql,
): Promise<void> {
  await tx.$executeRaw`
    WITH marked AS (
      UPDATE "File" f SET "deletedAt" = (now() AT TIME ZONE 'utc')
      WHERE f."deletedAt" IS NULL AND (${condition})
      RETURNING f."uploadedById", f."size"
    ), freed AS (
      SELECT "uploadedById" AS "userId", SUM("size")::bigint AS "bytes"
      FROM marked WHERE "uploadedById" IS NOT NULL
      GROUP BY "uploadedById"
    )
    UPDATE "User" u
    SET "storageUsedBytes" = GREATEST(0, u."storageUsedBytes" - freed."bytes")
    FROM freed WHERE u."id" = freed."userId"`;
}

/**
 * Whether a message carrying a file (`m`) keeps the file (`f`): only one by
 * its uploader does. Old rows where someone attached another person's file
 * don't count, so they can't keep it or decide who may read it.
 */
const HOLDS_FILE = Prisma.sql`m."authorId" IS NOT DISTINCT FROM f."uploadedById"`;

/**
 * After an edit took attachments off a message: releases those its author
 * uploaded that no message of theirs carries any more.
 */
export async function releaseRemovedAttachments(
  tx: Prisma.TransactionClient,
  authorId: string | null,
  fileIds: string[],
): Promise<void> {
  const removed = Prisma.sql`
      f."id" IN (${Prisma.join(fileIds)})
      AND f."resourceType" IN (
        ${ResourceType.MESSAGE_ATTACHMENT}::"ResourceType",
        ${ResourceType.ENCRYPTED_ATTACHMENT}::"ResourceType"
      )
      AND f."uploadedById" IS NOT DISTINCT FROM ${authorId}`;
  await lockFiles(tx, removed);
  await softDeleteFiles(
    tx,
    Prisma.sql`${removed}
      AND NOT EXISTS (
        SELECT 1 FROM "MessageAttachment" a
          JOIN "Message" m ON m."id" = a."messageId"
          WHERE a."fileId" = f."id" AND ${HOLDS_FILE}
      )`,
  );
}

/**
 * Releases the files of messages that are about to be deleted. Call it in the
 * same transaction, after lockForDelete and before the delete.
 *
 * `doomed` is SQL over `"Message" m` that picks those messages.
 *
 * A message attachment goes with them when it was uploaded for one of them, or
 * attached to one by its uploader, and no other message of the uploader still
 * carries it.
 * Library clips and other kinds of file are never taken. Every file uploaded
 * for a doomed message is also detached from it, or else the delete would
 * cascade to the file's row and leave the stored object with nothing pointing
 * at it; a file another message carries moves to that message, which is what
 * its readers' access is then checked against.
 */
export async function releaseMessageFiles(
  tx: Prisma.TransactionClient,
  doomed: Prisma.Sql,
): Promise<void> {
  const candidates = Prisma.sql`
      f."resourceType" IN (
        ${ResourceType.MESSAGE_ATTACHMENT}::"ResourceType",
        ${ResourceType.ENCRYPTED_ATTACHMENT}::"ResourceType"
      )
      AND f."id" IN (
        SELECT own."id" FROM "File" own
          JOIN "Message" m ON m."id" = own."fileMessageId"
          WHERE ${doomed}
        UNION
        SELECT a."fileId" FROM "MessageAttachment" a
          JOIN "Message" m ON m."id" = a."messageId"
          JOIN "File" used ON used."id" = a."fileId"
          WHERE (${doomed}) AND used."uploadedById" IS NOT DISTINCT FROM m."authorId"
      )`;
  await lockFiles(tx, candidates);
  await softDeleteFiles(
    tx,
    Prisma.sql`${candidates}
      AND NOT EXISTS (
        SELECT 1 FROM "MessageAttachment" a
          JOIN "Message" m ON m."id" = a."messageId"
          WHERE a."fileId" = f."id" AND (${doomed}) IS NOT TRUE
            AND ${HOLDS_FILE}
      )`,
  );

  await tx.$executeRaw`
    UPDATE "File" f SET "fileMessageId" = (
      SELECT a."messageId" FROM "MessageAttachment" a
        JOIN "Message" m ON m."id" = a."messageId"
        WHERE a."fileId" = f."id" AND (${doomed}) IS NOT TRUE
          AND ${HOLDS_FILE}
        ORDER BY (m."deletedAt" IS NOT NULL), m."sentAt", m."id"
        LIMIT 1
    )
    WHERE f."fileMessageId" IN (SELECT m."id" FROM "Message" m WHERE ${doomed})`;
}

/**
 * Releases the files a community or user owns, before deleting it: the delete
 * would otherwise cascade to their rows.
 */
export async function releaseOwnedFiles(
  tx: Prisma.TransactionClient,
  owner: { communityId: string } | { userId: string },
): Promise<void> {
  const owned =
    'communityId' in owner
      ? Prisma.sql`f."fileCommunityId" = ${owner.communityId}`
      : Prisma.sql`f."fileUserId" = ${owner.userId}
          OR (f."resourceType" = ${ResourceType.ENCRYPTED_ATTACHMENT}::"ResourceType"
            AND f."uploadedById" = ${owner.userId}
            AND f."fileMessageId" IS NULL)`;
  await softDeleteFiles(tx, owned);
  await tx.file.updateMany({
    where:
      'communityId' in owner
        ? { fileCommunityId: owner.communityId }
        : { fileUserId: owner.userId },
    data:
      'communityId' in owner ? { fileCommunityId: null } : { fileUserId: null },
  });
}

/**
 * SQL over `"File" f`: a user's avatar or banner that nothing points at any
 * more.
 */
export const UNUSED_PROFILE_PICTURE = Prisma.sql`
  f."deletedAt" IS NULL
  AND f."resourceType" IN (
    ${ResourceType.USER_AVATAR}::"ResourceType",
    ${ResourceType.USER_BANNER}::"ResourceType"
  )
  AND f."fileMessageId" IS NULL
  AND NOT EXISTS (SELECT 1 FROM "User" x
    WHERE x."avatarUrl" = f."id" OR x."bannerUrl" = f."id")
  AND NOT EXISTS (SELECT 1 FROM "Community" x
    WHERE x."avatar" = f."id" OR x."banner" = f."id")
  AND NOT EXISTS (SELECT 1 FROM "MessageAttachment" x WHERE x."fileId" = f."id")
  AND NOT EXISTS (SELECT 1 FROM "ReplayClip" x WHERE x."fileId" = f."id")
  AND NOT EXISTS (SELECT 1 FROM "CustomEmoji" x WHERE x."fileId" = f."id")
  AND NOT EXISTS (SELECT 1 FROM "SoundboardSound" x WHERE x."fileId" = f."id")`;

/**
 * Releases those of the files picked by `picked` (SQL over `"File" f`) that
 * are unused profile pictures.
 */
export async function releaseUnusedProfilePictures(
  tx: Prisma.TransactionClient,
  picked: Prisma.Sql,
): Promise<void> {
  // The storage goes back to the uploaders: their rows come before the files
  await tx.$queryRaw`
    SELECT "id" FROM "User" WHERE "id" IN (
      SELECT f."uploadedById" FROM "File" f WHERE ${picked}
    )
    ORDER BY "id" FOR NO KEY UPDATE`;
  // Not those already deleted: the clean-up job locks such a file, then the
  // users pointing at it
  await lockFiles(tx, Prisma.sql`(${picked}) AND f."deletedAt" IS NULL`);
  await softDeleteFiles(
    tx,
    Prisma.sql`(${picked}) AND ${UNUSED_PROFILE_PICTURE}`,
  );
}

/** How long an upload nothing took is left before it is released. */
export const UNUSED_UPLOAD_AGE_MS = 7 * 24 * 60 * 60 * 1000;

/**
 * SQL over `"File" f`: a message or clip upload from before `cutoff` that
 * nothing uses.
 * Every table and column that can point at a File has to be listed here; this
 * deletes users' files.
 */
export function unusedUpload(cutoff: Date): Prisma.Sql {
  // "uploadedAt" is a UTC timestamp without time zone
  const before = cutoff.toISOString().replace('Z', '');
  return Prisma.sql`
    f."deletedAt" IS NULL
    AND f."resourceType" IN (
      ${ResourceType.MESSAGE_ATTACHMENT}::"ResourceType",
      ${ResourceType.REPLAY_CLIP}::"ResourceType",
      ${ResourceType.ENCRYPTED_ATTACHMENT}::"ResourceType"
    )
    AND f."uploadedAt" < ${before}::timestamp(3)
    AND NOT EXISTS (SELECT 1 FROM "MessageAttachment" x WHERE x."fileId" = f."id")
    AND NOT EXISTS (SELECT 1 FROM "ReplayClip" x WHERE x."fileId" = f."id")
    AND NOT EXISTS (SELECT 1 FROM "CustomEmoji" x WHERE x."fileId" = f."id")
    AND NOT EXISTS (SELECT 1 FROM "SoundboardSound" x WHERE x."fileId" = f."id")
    AND NOT EXISTS (SELECT 1 FROM "User" x
      WHERE x."avatarUrl" = f."id" OR x."bannerUrl" = f."id")
    AND NOT EXISTS (SELECT 1 FROM "Community" x
      WHERE x."avatar" = f."id" OR x."banner" = f."id")
    AND NOT EXISTS (SELECT 1 FROM "Webhook" x
      WHERE strpos(x."avatarUrl", f."id") > 0)`;
}

/**
 * Releases those of `fileIds` that are still unused, giving the storage back,
 * and returns how many. An attach locks its files before it commits
 * (assertFilesStillLive), so it either is seen here or fails.
 */
export async function releaseUnusedUploads(
  tx: Prisma.TransactionClient,
  fileIds: string[],
  cutoff: Date,
): Promise<number> {
  const picked = Prisma.sql`f."id" IN (${Prisma.join(fileIds)})`;
  // The storage goes back to the uploaders: their rows come before the files
  await tx.$queryRaw`
    SELECT "id" FROM "User" WHERE "id" IN (
      SELECT f."uploadedById" FROM "File" f WHERE ${picked}
    )
    ORDER BY "id" FOR NO KEY UPDATE`;
  const live = Prisma.sql`${picked} AND f."deletedAt" IS NULL`;
  await lockFiles(tx, live);
  const countLive = async () => {
    const [{ count }] = await tx.$queryRaw<{ count: number }[]>`
      SELECT count(*)::int AS count FROM "File" f WHERE ${live}`;
    return count;
  };
  const before = await countLive();
  // A statement of its own, after the locks: it sees attaches that committed
  await softDeleteFiles(
    tx,
    Prisma.sql`(${picked}) AND ${unusedUpload(cutoff)}`,
  );
  return before - (await countLive());
}
