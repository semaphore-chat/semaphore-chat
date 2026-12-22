import { Prisma, ResourceType } from '@prisma/client';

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
 * After an edit took attachments off a message: releases those its author
 * uploaded that no message carries any more.
 */
export async function releaseRemovedAttachments(
  tx: Prisma.TransactionClient,
  authorId: string | null,
  fileIds: string[],
): Promise<void> {
  await softDeleteFiles(
    tx,
    Prisma.sql`
      f."id" IN (${Prisma.join(fileIds)})
      AND f."resourceType" = ${ResourceType.MESSAGE_ATTACHMENT}::"ResourceType"
      AND f."uploadedById" IS NOT DISTINCT FROM ${authorId}
      AND NOT EXISTS (
        SELECT 1 FROM "MessageAttachment" a WHERE a."fileId" = f."id"
      )`,
  );
}

/**
 * Releases the files of messages that are about to be deleted. Call it in the
 * same transaction, before the delete.
 *
 * `doomed` is SQL over `"Message" m` that picks those messages.
 *
 * A message attachment goes with them when it was uploaded for one of them, or
 * attached to one by its uploader, and no other message still carries it.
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
  await softDeleteFiles(
    tx,
    Prisma.sql`
      f."resourceType" = ${ResourceType.MESSAGE_ATTACHMENT}::"ResourceType"
      AND f."id" IN (
        SELECT own."id" FROM "File" own
          JOIN "Message" m ON m."id" = own."fileMessageId"
          WHERE ${doomed}
        UNION
        SELECT a."fileId" FROM "MessageAttachment" a
          JOIN "Message" m ON m."id" = a."messageId"
          JOIN "File" used ON used."id" = a."fileId"
          WHERE (${doomed}) AND used."uploadedById" IS NOT DISTINCT FROM m."authorId"
      )
      AND NOT EXISTS (
        SELECT 1 FROM "MessageAttachment" a
          JOIN "Message" m ON m."id" = a."messageId"
          WHERE a."fileId" = f."id" AND (${doomed}) IS NOT TRUE
      )`,
  );

  await tx.$executeRaw`
    UPDATE "File" f SET "fileMessageId" = (
      SELECT a."messageId" FROM "MessageAttachment" a
        JOIN "Message" m ON m."id" = a."messageId"
        WHERE a."fileId" = f."id" AND (${doomed}) IS NOT TRUE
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
      : Prisma.sql`f."fileUserId" = ${owner.userId}`;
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
