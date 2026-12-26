import { Prisma } from '@prisma/client';

/**
 * What an account or a community going away does to invites.
 *
 * A ban writes nothing to invites: each use looks at its creator
 * (communitiesOpenedBy), so lifting a ban or letting it run out gives them
 * back. Deleting an account or a community does write, in the caller's
 * transaction, locking the invite rows first, in id order, which is the lock a
 * use takes. The order with other locks is in channel-lock.util.
 */

/** A community ban that is in force now. */
export const activeBan = () => ({
  active: true,
  OR: [{ expiresAt: null }, { expiresAt: { gt: new Date() } }],
});

/**
 * The communities an invite opens, given who made it. Null: the invite is to
 * be treated as invalid, because its creator is banned from the server, or
 * from every community it names. An invite with no creator, or one naming no
 * community, is left as it is.
 *
 * For a use, call it in the use's transaction with the creator's User row
 * locked FOR SHARE: a ban takes that row, so it either shows up here or waits.
 */
export async function communitiesOpenedBy(
  db: Prisma.TransactionClient,
  invite: {
    createdById: string | null;
    defaultCommunities: { communityId: string }[];
  },
): Promise<string[] | null> {
  const { createdById } = invite;
  const named = invite.defaultCommunities.map((entry) => entry.communityId);
  if (createdById === null) return named;

  const creator = await db.user.findUnique({
    where: { id: createdById },
    select: { banned: true },
  });
  if (creator?.banned) return null;
  if (named.length === 0) return named;

  const bans = await db.communityBan.findMany({
    where: {
      userId: createdById,
      communityId: { in: named },
      ...activeBan(),
    },
    select: { communityId: true },
  });
  const closed = new Set(bans.map((ban) => ban.communityId));
  const open = named.filter((id) => !closed.has(id));
  return open.length > 0 ? open : null;
}

// Counted in the database: an account can have made very many invites
async function lockInvites(
  tx: Prisma.TransactionClient,
  condition: Prisma.Sql,
): Promise<void> {
  await tx.$queryRaw`
    SELECT count(*)::int FROM (
      SELECT i."id" FROM "InstanceInvite" i WHERE ${condition}
      ORDER BY i."id" FOR UPDATE
    ) locked`;
}

const names = (communityId: string) => Prisma.sql`
  EXISTS (SELECT 1 FROM "InstanceInviteDefaultCommunity" d
    WHERE d."inviteId" = i."id" AND d."communityId" = ${communityId})`;

/** Disable every invite an account created (the account is being deleted). */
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
