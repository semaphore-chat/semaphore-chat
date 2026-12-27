import { Prisma } from '@prisma/client';

/**
 * Row locks that serialize writes to who is on a private channel's member
 * list with the changes those writes depend on (the channel's visibility, the
 * user's community membership).
 *
 * Lock order everywhere: the Community row, then the channel row, then the
 * User row, then the community Membership row, then the ChannelMembership
 * row, then UserRoles rows, then Role rows. A path that takes only some of
 * them keeps to that order, so these paths can't deadlock each other. Two
 * users' memberships are taken in user id order.
 *
 * Posting a message locks, in this order: in a channel with slow mode, first of
 * all, an advisory lock on the channel and the sender (lockSlowmodeSender;
 * only posts take it, so nothing that holds a row waits for it); the channel
 * (key share) or DM group (share: storing an encryption record waits for it);
 * the users (the author, for a reply the parent's author, and those its spans
 * mention, by id; key share); for a reply the parent message (FOR NO KEY
 * UPDATE, before the reply is inserted); then, through the insert's foreign
 * keys, the other rows the message and its spans refer to (key share: the
 * quoted message, webhook, mentioned community, channel and alias group,
 * emoji); and the attached files last (FOR SHARE).
 *
 * InstanceInvite rows come after the User and Membership rows, in id order.
 * A use of an invite locks its own User row (key share) and the creator's (FOR
 * SHARE, which a ban of the creator waits for), in user id order, then the
 * invite. Account deletion (User, then its Membership rows) and community
 * deletion lock the invites they change afterwards (invite-lifecycle.util);
 * community deletion does so right after its Membership rows, because deleting
 * the account of someone who invited to it without being a member holds those
 * invites with no Membership row to wait on. Bans don't touch invites.
 *
 * UserRoles rows: rights rechecks share-lock one user's rows of one community
 * (lockUserRoles, in id order) after that user's membership. Leaving and
 * taking a role lock every top-role holder's row (assertKeepsTopHolder), so
 * they first lock the membership of the person losing the role, exclusively:
 * nobody can then be holding that person's rows while they are deleted.
 * Turning a channel private deletes other people's ChannelMembership rows
 * after the actor's role lock (and, in a save of permissions and privacy
 * together, after its share locks on the roles written for); removals of those
 * people don't wait for the actor's membership or channel list.
 *
 * Deleting a community locks its row FOR UPDATE first. Joining, sign-up,
 * assigning a role, leaving, kicking and banning take it FOR KEY SHARE before
 * anything else: they lock rows the deletion removes and then insert rows that
 * reference the community.
 *
 * The User row comes before the Membership because deleting an account locks
 * the User row (exclusive) and then, through the cascade, its Membership rows,
 * while a member-list insert would otherwise lock the Membership and then wait
 * for the User row (foreign key): a cycle. Taking the User row (FOR KEY SHARE,
 * which the insert's foreign key needs anyway) first makes the account
 * deletion wait or finish first. Removing a member
 * (removeCommunityMemberData) takes the same User key share before the
 * Membership FOR UPDATE: it inserts rows that reference the user later on (the
 * moderation log), which would otherwise wait for an account deletion that
 * waits for the Membership. It takes no channel lock, so it can't close a
 * cycle with the insert path. Paths that insert a Membership row (joining,
 * sign-up, creating a community) hold nothing else first, except the
 * community lock and joining's User row lock (below).
 *
 * - Changing a channel's visibility locks the channel FOR UPDATE.
 * - Inserting a member-list row locks the channel and the membership FOR
 *   SHARE (inserts don't wait for each other), then checks both.
 * - Removing a community member locks the membership FOR UPDATE, so an insert
 *   that checked it either commits first (and the removal deletes its row) or
 *   waits and then finds the membership gone.
 * - Joining and banning lock the User row FOR NO KEY UPDATE (they wait for
 *   each other, not for key shares), so a ban of someone who is not a member
 *   and their join can't miss each other.
 */

/**
 * Lock a channel row.
 * @param mode UPDATE for a visibility change, SHARE for an insert that
 *   depends on the visibility, KEY SHARE to keep the channel from being
 *   deleted (what a foreign key takes)
 * @returns The locked row's visibility, or null if the channel is gone
 */
export async function lockChannel(
  tx: Prisma.TransactionClient,
  channelId: string,
  mode: 'UPDATE' | 'SHARE' | 'KEY SHARE',
): Promise<{ isPrivate: boolean } | null> {
  // channel-visibility: reads the visibility flag under a row lock
  const rows =
    mode === 'UPDATE'
      ? await tx.$queryRaw<{ isPrivate: boolean }[]>`
    SELECT "isPrivate" FROM "Channel" WHERE "id" = ${channelId} FOR UPDATE`
      : mode === 'SHARE'
        ? await tx.$queryRaw<{ isPrivate: boolean }[]>`
    SELECT "isPrivate" FROM "Channel" WHERE "id" = ${channelId} FOR SHARE`
        : await tx.$queryRaw<{ isPrivate: boolean }[]>`
    SELECT "isPrivate" FROM "Channel" WHERE "id" = ${channelId} FOR KEY SHARE`;
  return rows[0] ?? null;
}

/**
 * Serialises one user's posts to one channel for the rest of the transaction: a
 * transaction-scoped Postgres advisory lock. Call it before any other lock.
 */
export async function lockSlowmodeSender(
  tx: Prisma.TransactionClient,
  channelId: string,
  userId: string,
): Promise<void> {
  const key = `slowmode:${channelId}:${userId}`;
  // $executeRaw: pg_advisory_xact_lock returns `void`, which $queryRaw cannot deserialise.
  await tx.$executeRaw`SELECT pg_advisory_xact_lock(hashtextextended(${key}, 0))`;
}

/**
 * Lock a DM group row (share) against its deletion and against an encryption
 * record being stored.
 * @returns Whether the group exists
 */
export async function lockDirectMessageGroupShared(
  tx: Prisma.TransactionClient,
  groupId: string,
): Promise<boolean> {
  const rows = await tx.$queryRaw<{ id: string }[]>`
    SELECT "id" FROM "DirectMessageGroup" WHERE "id" = ${groupId} FOR SHARE`;
  return rows.length > 0;
}

/**
 * Lock a message that is about to get a reply, against its removal.
 * @returns Whether it is there to reply to
 */
export async function lockParentMessage(
  tx: Prisma.TransactionClient,
  messageId: string,
): Promise<boolean> {
  const rows = await tx.$queryRaw<{ deletedAt: Date | null }[]>`
    SELECT "deletedAt" FROM "Message"
    WHERE "id" = ${messageId} FOR NO KEY UPDATE`;
  return rows.length > 0 && !rows[0].deletedAt;
}

/**
 * Lock a user's User row (key share), before rows that account deletion takes
 * after it.
 * @returns Whether the user exists
 */
export async function lockUserShared(
  tx: Prisma.TransactionClient,
  userId: string,
): Promise<boolean> {
  const users = await tx.$queryRaw<{ id: string }[]>`
    SELECT "id" FROM "User" WHERE "id" = ${userId} FOR KEY SHARE`;
  return users.length > 0;
}

/**
 * Lock a user's User row (key share) and then their community Membership row
 * (shared), in the order documented above.
 * @returns Whether the user and the membership exist
 */
export async function lockMembershipShared(
  tx: Prisma.TransactionClient,
  userId: string,
  communityId: string,
): Promise<boolean> {
  if (!(await lockUserShared(tx, userId))) return false;
  const rows = await tx.$queryRaw<{ id: string }[]>`
    SELECT "id" FROM "Membership"
    WHERE "userId" = ${userId} AND "communityId" = ${communityId} FOR SHARE`;
  return rows.length > 0;
}

/**
 * Lock a user's User row (key share) and then their community Membership row
 * (exclusive), for removing it. A user row that is gone is skipped: the
 * membership went with it.
 * @returns Whether the membership exists
 */
export async function lockMembershipForRemoval(
  tx: Prisma.TransactionClient,
  userId: string,
  communityId: string,
): Promise<boolean> {
  await tx.$queryRaw`
    SELECT "id" FROM "User" WHERE "id" = ${userId} FOR KEY SHARE`;
  const rows = await tx.$queryRaw<{ id: string }[]>`
    SELECT "id" FROM "Membership"
    WHERE "userId" = ${userId} AND "communityId" = ${communityId} FOR UPDATE`;
  return rows.length > 0;
}

/**
 * Lock a community row (key share) against its deletion. Take it before any
 * other lock.
 * @returns Whether the community exists
 */
export async function lockCommunityShared(
  tx: Prisma.TransactionClient,
  communityId: string,
): Promise<boolean> {
  const rows = await tx.$queryRaw<{ id: string }[]>`
    SELECT "id" FROM "Community" WHERE "id" = ${communityId} FOR KEY SHARE`;
  return rows.length > 0;
}

/** Serialize joining a community with banning from it. */
export async function lockUserForMembership(
  tx: Prisma.TransactionClient,
  userId: string,
): Promise<void> {
  await tx.$queryRaw`
    SELECT "id" FROM "User" WHERE "id" = ${userId} FOR NO KEY UPDATE`;
}
