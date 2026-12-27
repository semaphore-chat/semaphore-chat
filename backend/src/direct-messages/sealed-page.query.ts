import { Prisma } from '@prisma/client';
import type { PageKey } from '@/common/utils/page-token.utils';

/** A sealed message of a page, before its bytes are read. */
export interface SealedPageRow {
  id: string;
  sentAt: Date;
  size: number;
}

/**
 * The newest `limit` sealed messages of a DM after `key`: their ids and sizes,
 * without reading the bytes. It walks the partial index on sealed messages, so
 * the cost doesn't grow with the history.
 */
export function sealedPageQuery(
  dmId: string,
  key: PageKey | undefined,
  limit: number,
): Prisma.Sql {
  // The first comparison is implied by the second; it lets the index scan
  // start at the key
  const after = key
    ? Prisma.sql`AND "sentAt" <= ${key.sentAt}
        AND ("sentAt" < ${key.sentAt} OR "id" < ${key.id})`
    : Prisma.empty;
  return Prisma.sql`
    SELECT "id", "sentAt", octet_length("sealed") AS "size"
    FROM "Message"
    WHERE "directMessageGroupId" = ${dmId}
      AND "sealed" IS NOT NULL
      AND "deletedAt" IS NULL
      ${after}
    ORDER BY "sentAt" DESC, "id" DESC
    LIMIT ${limit}
  `;
}
