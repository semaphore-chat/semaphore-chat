/**
 * Page cursors for member lists. A cursor carries the last row's `joinedAt`
 * and `id`, so it still works after that person has left. `joinedAt` is
 * TIMESTAMP(3), so the milliseconds of a Date hold all of it.
 */
import { BadRequestException } from '@nestjs/common';
import { Prisma } from '@prisma/client';

export interface MemberPageKey {
  joinedAt: Date;
  id: string;
}

interface MembershipLookup {
  membership: {
    findFirst(args: {
      where: { id: string; communityId: string };
      select: { joinedAt: true; id: true };
    }): PromiseLike<MemberPageKey | null>;
  };
}

// At most 14 digits: longer numbers are past what a Date or the database holds.
// The id's characters leave out NUL, which Postgres refuses.
const TOKEN = /^(?:(\d{1,14})_)?([A-Za-z0-9-]+)$/;

export function encodeMemberPageToken({ joinedAt, id }: MemberPageKey): string {
  return `${joinedAt.getTime()}_${id}`;
}

/**
 * The position a token stands for. A bare membership id is accepted too (lists
 * opened before tokens carried the position) while that row exists; anything
 * else is a 400.
 */
export async function readMemberPageToken(
  db: MembershipLookup,
  communityId: string,
  token: string,
): Promise<MemberPageKey> {
  const match = TOKEN.exec(token);
  if (match) {
    const [, millis, id] = match;
    if (millis) return { joinedAt: new Date(Number(millis)), id };
    const row = await db.membership.findFirst({
      where: { id, communityId },
      select: { joinedAt: true, id: true },
    });
    if (row) return row;
  }
  throw new BadRequestException('Invalid continuation token');
}

/** Prisma filter for the rows after `key`, in (joinedAt, id) order. */
export function afterMemberPageKey({
  joinedAt,
  id,
}: MemberPageKey): Prisma.MembershipWhereInput {
  return {
    // Implied by the OR; stated so the index scan starts at the key
    joinedAt: { gte: joinedAt },
    OR: [{ joinedAt: { gt: joinedAt } }, { joinedAt, id: { gt: id } }],
  };
}
