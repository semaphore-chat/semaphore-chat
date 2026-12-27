import { Prisma } from '@prisma/client';

/**
 * Row locks for the encrypted-DM device lists, devices, keys and records.
 *
 * Lists and devices: every path that changes a person's list or devices takes,
 * in this order, that person's User row (FOR NO KEY UPDATE), then their newest
 * E2eeDeviceList row (FOR UPDATE). Taking the User row first serializes two
 * first lists and account deletion, which locks the User row FOR UPDATE; the
 * list row then serializes entries for one generation. The list row is read
 * again through the locked select, never reused from before the lock.
 *
 * Keys of a DM: every path that stores or checks sending keys takes, in this
 * order, the DirectMessageGroup row (FOR SHARE), both people's User rows in
 * user id order (FOR NO KEY UPDATE), then their newest E2eeDeviceList rows in
 * user id order (FOR UPDATE). Records take the DM row FOR NO KEY UPDATE, then
 * the same User and list rows. A post and an edit take the DM row FOR SHARE,
 * and a sealed post then both people's User rows FOR KEY SHARE and newest list
 * rows FOR SHARE. So a record and a post, edit or key upload of its DM wait
 * for each other, while the key share a foreign key takes on the DM row passes
 * all of them. List changes take the User and list rows, so all of them
 * serialize with a key upload in this order. Paths that touch only the
 * caller's own User row and list take that same order.
 */
export async function lockUserForE2ee(
  tx: Prisma.TransactionClient,
  userId: string,
): Promise<boolean> {
  const rows = await tx.$queryRaw<{ id: string }[]>`
    SELECT "id" FROM "User" WHERE "id" = ${userId} FOR NO KEY UPDATE`;
  return rows.length > 0;
}

export interface LockedE2eeListRow {
  id: string;
  userId: string;
  generation: bigint;
  entries: Uint8Array;
  number: bigint;
  head: Uint8Array;
  identity: Uint8Array;
}

/**
 * Lock and return the person's newest list row. Call after lockUserForE2ee.
 */
export async function lockNewestE2eeList(
  tx: Prisma.TransactionClient,
  userId: string,
): Promise<LockedE2eeListRow | null> {
  const rows = await tx.$queryRaw<LockedE2eeListRow[]>`
    SELECT "id", "userId", "generation", "entries", "number", "head", "identity"
    FROM "E2eeDeviceList"
    WHERE "userId" = ${userId}
    ORDER BY "generation" DESC
    LIMIT 1
    FOR UPDATE`;
  return rows[0] ?? null;
}

/**
 * Lock a DM row (FOR SHARE) before the people's User and list rows. A record
 * change locks it FOR NO KEY UPDATE, so a key upload waits for it or the reverse.
 */
export async function lockDirectMessageForE2ee(
  tx: Prisma.TransactionClient,
  dmId: string,
): Promise<boolean> {
  const rows = await tx.$queryRaw<{ id: string }[]>`
    SELECT "id" FROM "DirectMessageGroup" WHERE "id" = ${dmId} FOR SHARE`;
  return rows.length > 0;
}

/**
 * Lock each person's User row in user id order, then each newest list row in
 * user id order. Returns the locked list rows by user id, or null when a User
 * row is gone.
 */
export async function lockE2eeUsersAndLists(
  tx: Prisma.TransactionClient,
  userIds: readonly string[],
): Promise<Map<string, LockedE2eeListRow | null> | null> {
  const ordered = [...new Set(userIds)].sort();
  for (const userId of ordered) {
    if (!(await lockUserForE2ee(tx, userId))) return null;
  }
  const lists = new Map<string, LockedE2eeListRow | null>();
  for (const userId of ordered) {
    lists.set(userId, await lockNewestE2eeList(tx, userId));
  }
  return lists;
}

/**
 * Keeps each person's newest list as it is while a sealed message is stored:
 * a share lock on the list row, in user id order. A list change takes that row
 * FOR UPDATE. A new generation can be stored while this waits, so read the
 * heads again after it.
 */
export async function lockNewestE2eeListsShared(
  tx: Prisma.TransactionClient,
  userIds: readonly string[],
): Promise<void> {
  for (const userId of [...new Set(userIds)].sort()) {
    await tx.$queryRaw`
      SELECT "id" FROM "E2eeDeviceList"
      WHERE "userId" = ${userId}
      ORDER BY "generation" DESC
      LIMIT 1
      FOR SHARE`;
  }
}

/**
 * The DM row, for storing a record: it conflicts with the share lock a post,
 * an edit and a key upload take, so each of them is either done or reads the
 * state after the record. Rows that only refer to the DM (a notification) are
 * inserted meanwhile.
 */
export async function lockDirectMessageForRecord(
  tx: Prisma.TransactionClient,
  dmId: string,
): Promise<boolean> {
  const rows = await tx.$queryRaw<{ id: string }[]>`
    SELECT "id" FROM "DirectMessageGroup" WHERE "id" = ${dmId} FOR NO KEY UPDATE`;
  return rows.length > 0;
}
