import { Prisma } from '@prisma/client';

/**
 * Row locks that serialize writes to who is on a private channel's member
 * list with the changes those writes depend on (the channel's visibility, the
 * user's community membership).
 *
 * Lock order everywhere: the channel row first, then the community
 * Membership row. A path that takes only one of them keeps to that order, so
 * these paths can't deadlock each other.
 *
 * - Changing a channel's visibility locks the channel FOR UPDATE.
 * - Inserting a member-list row locks the channel and the membership FOR
 *   SHARE (inserts don't wait for each other), then checks both.
 * - Removing a community member locks the membership FOR UPDATE, so an insert
 *   that checked it either commits first (and the removal deletes its row) or
 *   waits and then finds the membership gone.
 */

/**
 * Lock a channel row.
 * @param mode UPDATE for a visibility change, SHARE for an insert that
 *   depends on the visibility
 * @returns The locked row's visibility, or null if the channel is gone
 */
export async function lockChannel(
  tx: Prisma.TransactionClient,
  channelId: string,
  mode: 'UPDATE' | 'SHARE',
): Promise<{ isPrivate: boolean } | null> {
  // channel-visibility: reads the visibility flag under a row lock
  const rows =
    mode === 'UPDATE'
      ? await tx.$queryRaw<{ isPrivate: boolean }[]>`
    SELECT "isPrivate" FROM "Channel" WHERE "id" = ${channelId} FOR UPDATE`
      : await tx.$queryRaw<{ isPrivate: boolean }[]>`
    SELECT "isPrivate" FROM "Channel" WHERE "id" = ${channelId} FOR SHARE`;
  return rows[0] ?? null;
}

/**
 * Lock a user's community Membership row (shared).
 * @returns Whether the membership exists
 */
export async function lockMembershipShared(
  tx: Prisma.TransactionClient,
  userId: string,
  communityId: string,
): Promise<boolean> {
  const rows = await tx.$queryRaw<{ id: string }[]>`
    SELECT "id" FROM "Membership"
    WHERE "userId" = ${userId} AND "communityId" = ${communityId} FOR SHARE`;
  return rows.length > 0;
}

/**
 * Lock a user's community Membership row (exclusive), for removing it.
 */
export async function lockMembershipForRemoval(
  tx: Prisma.TransactionClient,
  userId: string,
  communityId: string,
): Promise<void> {
  await tx.$queryRaw`
    SELECT "id" FROM "Membership"
    WHERE "userId" = ${userId} AND "communityId" = ${communityId} FOR UPDATE`;
}
