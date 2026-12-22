/**
 * Page cursors for message lists. A cursor carries the last row's `sentAt` and
 * `id`, so it still works after that message is deleted.
 */
export interface PageKey {
  sentAt: Date;
  id: string;
}

interface MessageLookup {
  message: {
    findUnique(args: {
      where: { id: string };
      select: { sentAt: true; id: true };
    }): PromiseLike<PageKey | null>;
  };
}

/** `sentAt` is a Date on a database row and an ISO string on a DTO. */
export function encodePageToken({
  sentAt,
  id,
}: {
  sentAt: Date | string;
  id: string;
}): string {
  return `${new Date(sentAt).getTime()}_${id}`;
}

/**
 * The position a token stands for. A bare message id is accepted too (older
 * tokens, and clients that page from a message they hold); null when that
 * message is gone, or the token means nothing.
 */
export async function readPageToken(
  db: MessageLookup,
  token: string,
): Promise<PageKey | null> {
  const encoded = /^(\d{1,15})_(.+)$/.exec(token);
  if (encoded) {
    return { sentAt: new Date(Number(encoded[1])), id: encoded[2] };
  }
  return db.message.findUnique({
    where: { id: token },
    select: { sentAt: true, id: true },
  });
}

/** Prisma filter for the rows after `key`, in (sentAt, id) order. */
export function afterPageKey({ sentAt, id }: PageKey, order: 'asc' | 'desc') {
  const beyond = order === 'asc' ? 'gt' : 'lt';
  return {
    OR: [{ sentAt: { [beyond]: sentAt } }, { sentAt, id: { [beyond]: id } }],
  };
}
