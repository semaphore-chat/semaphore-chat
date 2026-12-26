import { ForbiddenException } from '@nestjs/common';
import { Prisma, ResourceType } from '@prisma/client';
import { ErrorCode } from '@semaphore-chat/shared';

/**
 * Avatars, banners, emoji and the like belong to their owner, not a message.
 * A `REPLAY_CLIP` upload is attached only once it is a clip: registering is
 * what checks the file.
 */
const ATTACHABLE: Prisma.FileWhereInput = {
  OR: [
    { resourceType: ResourceType.MESSAGE_ATTACHMENT },
    { resourceType: ResourceType.REPLAY_CLIP, replayClips: { some: {} } },
  ],
};

/** Minimal Prisma-client surface, so a transaction client works too. */
interface AttachableFilesDb {
  file: {
    count(args: { where: Prisma.FileWhereInput }): Promise<number>;
  };
}

/**
 * Pointing something at a file only works for files the user uploaded, of the
 * type that thing uses. A missing file gets the same error, so this can't be
 * used to test whether an id exists.
 */
export async function assertOwnFiles(
  db: AttachableFilesDb,
  userId: string,
  fileIds: readonly unknown[],
  types: ResourceType[] | Prisma.FileWhereInput,
  message: string,
): Promise<void> {
  if (fileIds.length === 0) return;

  const denied = new ForbiddenException(message, {
    description: 'Forbidden',
    errorCode: ErrorCode.FILE_NOT_OWNED,
  });
  // `attachments` is only validated as an array.
  if (fileIds.some((fileId) => typeof fileId !== 'string')) throw denied;

  const unique = [...new Set(fileIds as string[])];
  const attachable = await db.file.count({
    where: {
      id: { in: unique },
      uploadedById: userId,
      deletedAt: null,
      ...(Array.isArray(types) ? { resourceType: { in: types } } : types),
    },
  });
  if (attachable !== unique.length) throw denied;
}

/**
 * A message may only carry files its author uploaded. An attachment shows the
 * file's metadata to everyone who can read the message, and removing it can
 * delete the file.
 */
export function assertFilesAttachable(
  db: AttachableFilesDb,
  userId: string,
  fileIds: readonly unknown[],
): Promise<void> {
  return assertOwnFiles(
    db,
    userId,
    fileIds,
    ATTACHABLE,
    'You can only attach files you uploaded',
  );
}
