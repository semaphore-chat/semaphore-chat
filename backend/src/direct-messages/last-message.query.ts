import { Prisma } from '@prisma/client';

/**
 * The id of the newest message of each of these DMs (a DM without messages has
 * none). One `LIMIT 1` walk of the (directMessageGroupId, sentAt) index per DM,
 * so the cost doesn't grow with the history.
 */
export function lastDmMessageIdsQuery(groupIds: string[]): Prisma.Sql {
  return Prisma.sql`
    SELECT m."id"
    FROM unnest(${groupIds}::text[]) AS g("groupId")
    CROSS JOIN LATERAL (
      SELECT "id" FROM "Message"
      WHERE "directMessageGroupId" = g."groupId"
      ORDER BY "sentAt" DESC
      LIMIT 1
    ) m
  `;
}
