import { Prisma } from '@prisma/client';

/**
 * What happens to invites when an account or a community goes away, in the
 * caller's transaction. Each locks its invite rows first, in id order, which
 * is the lock a redemption takes: whichever of the two comes second sees what
 * the first one did. The order with other locks is in channel-lock.util.
 */
async function lockInvites(
  tx: Prisma.TransactionClient,
  condition: Prisma.Sql,
): Promise<void> {
  await tx.$queryRaw`
    SELECT i."id" FROM "InstanceInvite" i WHERE ${condition}
    ORDER BY i."id" FOR UPDATE`;
}

const names = (communityId: string) => Prisma.sql`
  EXISTS (SELECT 1 FROM "InstanceInviteDefaultCommunity" d
    WHERE d."inviteId" = i."id" AND d."communityId" = ${communityId})`;

/** Disable every invite an account created (the account is banned or deleted). */
export async function disableInvitesOfAccount(
  tx: Prisma.TransactionClient,
  userId: string,
): Promise<void> {
  await lockInvites(tx, Prisma.sql`i."createdById" = ${userId}`);
  await tx.instanceInvite.updateMany({
    where: { createdById: userId },
    data: { disabled: true },
  });
}

/**
 * For an account banned from a community: disable its invites that name only
 * that community, and take the community out of those that name others too.
 */
export async function withdrawCommunityFromInvitesOf(
  tx: Prisma.TransactionClient,
  userId: string,
  communityId: string,
): Promise<void> {
  await lockInvites(
    tx,
    Prisma.sql`i."createdById" = ${userId} AND ${names(communityId)}`,
  );
  await tx.instanceInvite.updateMany({
    where: {
      createdById: userId,
      defaultCommunities: { some: { communityId }, every: { communityId } },
    },
    data: { disabled: true },
  });
  await tx.instanceInviteDefaultCommunity.deleteMany({
    where: {
      communityId,
      invite: {
        createdById: userId,
        defaultCommunities: { some: { communityId: { not: communityId } } },
      },
    },
  });
}

/**
 * Delete the invites that name this community and no other. Call it before the
 * community row is deleted, which takes its entries out of the other invites.
 */
export async function deleteInvitesOnlyFor(
  tx: Prisma.TransactionClient,
  communityId: string,
): Promise<void> {
  await lockInvites(tx, names(communityId));
  await tx.instanceInvite.deleteMany({
    where: {
      defaultCommunities: { some: { communityId }, every: { communityId } },
    },
  });
}
