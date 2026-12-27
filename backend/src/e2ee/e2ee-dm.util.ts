import { Prisma } from '@prisma/client';
import { e2ee } from '@semaphore-chat/shared';
import { E2EE_RECORD_ON } from './e2ee.constants';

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

/** Whether the DM is encrypted after its newest record. Read after the DM lock. */
export async function isDmEncrypted(
  tx: Prisma.TransactionClient,
  dmId: string,
): Promise<boolean> {
  const newest = await tx.dmEncryptionChange.findFirst({
    where: { directMessageGroupId: dmId },
    orderBy: { number: 'desc' },
    select: { encrypted: true },
  });
  return newest?.encrypted ?? false;
}

/** Whether any record ever turned the DM's encryption on. */
export async function wasDmEverEncrypted(
  tx: Prisma.TransactionClient,
  dmId: string,
): Promise<boolean> {
  const on = await tx.dmEncryptionChange.findFirst({
    where: { directMessageGroupId: dmId, kind: E2EE_RECORD_ON },
    select: { number: true },
  });
  return on !== null;
}
