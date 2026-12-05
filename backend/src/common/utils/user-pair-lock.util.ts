import { Prisma } from '@prisma/client';

/**
 * The advisory-lock key text for a pair of users: the same for (a, b) and (b, a).
 */
export function userPairLockKey(userA: string, userB: string): string {
  const [first, second] = [userA, userB].sort();
  return `user-pair:${first}:${second}`;
}

/**
 * Serialises everything that changes how two users relate (block, friend request, accept) for the rest of the
 * transaction: a transaction-scoped Postgres advisory lock on a stable hash of the sorted pair. Call it first inside
 * `$transaction`, before reading the rows the decision rests on.
 */
export async function lockUserPair(
  tx: Prisma.TransactionClient,
  userA: string,
  userB: string,
): Promise<void> {
  // $executeRaw: pg_advisory_xact_lock returns `void`, which $queryRaw cannot deserialise.
  await tx.$executeRaw`SELECT pg_advisory_xact_lock(hashtextextended(${userPairLockKey(userA, userB)}, 0))`;
}
