import { Prisma } from '@prisma/client';
import { e2ee } from '@semaphore-chat/shared';

export interface NewestDmRecord {
  readonly number: number;
  readonly hash: Uint8Array;
}

/**
 * The newest on/off record of a DM, or null when the chat has none. Read
 * inside a transaction that holds the DM row lock.
 */
export async function newestRecord(
  tx: Prisma.TransactionClient,
  dmId: string,
): Promise<NewestDmRecord | null> {
  const row = await tx.dmEncryptionChange.findFirst({
    where: { directMessageGroupId: dmId },
    orderBy: { number: 'desc' },
    select: { number: true, hash: true },
  });
  if (row === null) return null;
  const hash = e2ee.hashFromBytes(row.hash);
  if (hash === null) throw new Error('Stored DM record hash is not 32 bytes');
  return { number: Number(row.number), hash };
}
