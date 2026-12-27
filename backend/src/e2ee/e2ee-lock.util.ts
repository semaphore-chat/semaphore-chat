import { Prisma } from '@prisma/client';

/**
 * Row locks for the encrypted-DM device lists and devices.
 *
 * Every path that changes a person's list or devices takes, in this order:
 * that person's User row (FOR NO KEY UPDATE), then their newest
 * E2eeDeviceList row (FOR UPDATE). Taking the User row first serializes two
 * first lists and account deletion, which locks the User row FOR UPDATE; the
 * list row then serializes entries for one generation. The list row is read
 * again through the locked select, never reused from before the lock.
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
