import { describe, it, expect, afterAll } from 'vitest';
import { shouldGroupWithPrevious } from '../../utils/messageGrouping';
import { createMessage } from '../test-utils/factories';
// Also run by semaphore-core (model/row_facts.rs) and the Android app.
import vectors from '../../../../native/fixtures/rows/grouping.json';

interface Row {
  authorId: string | null;
  webhook?: { id: string; name: string };
  sentAt: string;
  reply?: boolean;
  replyCount?: number;
  removed?: boolean;
}

const message = (row: Row) =>
  createMessage({
    authorId: row.authorId,
    webhook: row.webhook ? { ...row.webhook, avatarUrl: null } : null,
    sentAt: row.sentAt,
    replyToId: row.reply ? 'quoted' : null,
    replyCount: row.replyCount ?? 0,
    deletedAt: row.removed ? row.sentAt : null,
  });

describe('grouping vectors', () => {
  const zone = process.env.TZ;
  afterAll(() => {
    if (zone === undefined) delete process.env.TZ;
    else process.env.TZ = zone;
  });

  it.each(vectors)('$name', (vector) => {
    // `Date` reads TZ on each call, so the calendar day follows the vector's zone.
    process.env.TZ = vector.zone;
    expect(shouldGroupWithPrevious(message(vector.previous as Row), message(vector.row as Row))).toBe(vector.continues);
  });
});
