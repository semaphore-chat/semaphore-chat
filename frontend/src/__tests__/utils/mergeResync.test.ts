import { describe, it, expect } from 'vitest';
import { anchorsOf, mergeResync, mergeThreadResync, serverIdsOf } from '../../utils/mergeResync';
import type { MessagesInfiniteData, MessagesPage } from '../../utils/messageCacheUpdaters';
import { MESSAGE_MAX_PAGES } from '../../utils/messageQueryKeys';
import type { Message } from '../../types/message.type';
import type { ThreadRepliesResponseDto } from '../../api-client';
import { createMessage } from '../test-utils';

/** Message `n`; a higher number is newer. */
const msg = (n: number, extra: Partial<Message> = {}): Message =>
  createMessage({ id: `m${n}`, sentAt: new Date(Date.UTC(2026, 0, 1) + n * 1000).toISOString(), ...extra });

const unsent = (n: number, sendStatus: 'pending' | 'failed') =>
  msg(n, { id: `pending-n${n}`, clientId: `pending-n${n}`, clientNonce: `n${n}`, sendStatus });

/** A page of rows, newest first. */
const page = (messages: Message[], continuationToken = ''): MessagesPage => ({ messages, continuationToken });

const data = (...pages: MessagesPage[]): MessagesInfiniteData => ({
  pages,
  pageParams: ['', ...pages.slice(0, -1).map((p) => p.continuationToken)],
});

const ids = (result: MessagesInfiniteData) => result.pages.flatMap((p) => p.messages.map((m) => m.id));
const find = (result: MessagesInfiniteData, id: string) =>
  result.pages.flatMap((p) => p.messages).find((m) => m.id === id);

/**
 * Merge, with the anchors taken from `loaded` and rows that arrived since added on top of it. They arrived during the
 * read, unless named in `before` (cached when the read started).
 */
function resync(loaded: MessagesInfiniteData, answer: MessagesPage[], since: Message[] = [], before: Message[] = []) {
  const [first, ...rest] = loaded.pages;
  const cached = { ...loaded, pages: [{ ...first, messages: [...since, ...first.messages] }, ...rest] };
  const known = serverIdsOf(loaded);
  for (const m of before) known.add(m.id);
  return mergeResync(cached, anchorsOf(loaded), answer, known);
}

describe('mergeResync', () => {
  it('1: puts gap rows between old rows and rows that arrived since', () => {
    const result = resync(data(page([msg(2), msg(1)])), [page([msg(4), msg(3), msg(2), msg(1)])], [msg(5)]);
    expect(ids(result)).toEqual(['m5', 'm4', 'm3', 'm2', 'm1']);
    expect(result.pageParams).toEqual(['']);
  });

  it('2: takes an edit, reaction, pin and reply count from the gap from the answer', () => {
    const changed = msg(1, {
      editedAt: '2026-01-02T00:00:00.000Z',
      reactions: [{ emoji: '👍', userIds: ['u'] }],
      pinned: true,
      replyCount: 3,
    });
    const result = resync(data(page([msg(1, { clientId: 'pending-x' })])), [page([changed])]);
    expect(find(result, 'm1')).toEqual({ ...changed, clientId: 'pending-x' });
  });

  it('3: drops rows deleted in the gap, the oldest one too, and adds nothing below', () => {
    const loaded = data(page([msg(4), msg(3), msg(2)], 'm2'));
    const result = resync(loaded, [page([msg(4), msg(1), msg(0)], 'm0')]);
    expect(ids(result)).toEqual(['m4']);
    expect(result.pages[0].continuationToken).toBe('m4');
  });

  it('4: keeps unsent rows on top until the answer has their nonce, then keeps their clientId', () => {
    const loaded = data(page([unsent(8, 'pending'), unsent(7, 'failed'), msg(1)]));
    const without = resync(loaded, [page([msg(2), msg(1)])]);
    expect(ids(without)).toEqual(['pending-n8', 'pending-n7', 'm2', 'm1']);

    const withBoth = resync(loaded, [page([msg(8, { clientNonce: 'n8' }), msg(7, { clientNonce: 'n7' }), msg(1)])]);
    expect(ids(withBoth)).toEqual(['m8', 'm7', 'm1']);
    expect(find(withBoth, 'm8')?.clientId).toBe('pending-n8');
    expect(find(withBoth, 'm7')?.clientId).toBe('pending-n7');
  });

  it("4: another author's message with the same nonce replaces nothing", () => {
    const loaded = data(page([unsent(8, 'pending'), msg(1)]));
    const result = resync(loaded, [page([msg(2, { clientNonce: 'n8', authorId: 'other' }), msg(1)])]);
    expect(ids(result)).toEqual(['pending-n8', 'm2', 'm1']);
  });

  it('5: keeps an acked row the answer lacks, also below a newer anchor', () => {
    const acked = msg(3, { clientId: 'pending-x' });
    const loaded = data(page([msg(2), msg(1)]));
    const cached = data(page([msg(4), acked, msg(2), msg(1)]));
    const known = new Set(['m4', 'm2', 'm1']); // m3 was acked during the read
    const result = mergeResync(cached, anchorsOf(loaded), [page([msg(2), msg(1)])], known);
    expect(ids(result)).toContain('m3');
  });

  it('5: drops a row that was already cached when the read started and the answer lacks', () => {
    const between = msg(10); // arrived between two gaps, deleted in the second
    const result = resync(data(page([msg(2), msg(1)])), [page([msg(12), msg(2), msg(1)])], [between], [between]);
    expect(ids(result)).toEqual(['m12', 'm2', 'm1']);
  });

  it('5: a sent row keeps its clientId for good, and does not move to the top for it', () => {
    const mine = msg(3, { clientId: 'pending-x' });
    const loaded = data(page([msg(2), msg(1)], 'm1'));
    const result = resync(loaded, [page([msg(50), msg(49)], 'm49')], [mine], [mine]);
    expect(ids(result)).toEqual(['m50', 'm49']);
  });

  it('6: keeps an older page loaded meanwhile, with its token', () => {
    const cached = data(page([msg(20), msg(19)], 'm19'), page([msg(18), msg(17)], 'm17'));
    const anchors = anchorsOf(data(page([msg(20), msg(19)], 'm19')));
    const known = serverIdsOf(data(page([msg(20), msg(19)], 'm19')));
    const result = mergeResync(cached, anchors, [page([msg(21), msg(20), msg(19)], 'm19')], known);
    expect(ids(result)).toEqual(['m21', 'm20', 'm19', 'm18', 'm17']);
    expect(result.pages.map((p) => p.continuationToken)).toEqual(['m19', 'm17']);
    expect(result.pageParams).toEqual(['', 'm19']);
  });

  it('6: keeps my own message below what a capped read reached', () => {
    const mine = msg(2, { clientId: 'pending-x' });
    const result = resync(data(page([msg(4), msg(3), mine, msg(1)], 'm1')), [page([msg(10), msg(4), msg(3)], 'm3')]);
    expect(ids(result)).toEqual(['m10', 'm4', 'm3', 'm2', 'm1']);
  });

  it('7: drops old rows when the gap is longer than the read', () => {
    const result = resync(data(page([msg(2), msg(1)], 'm1')), [page([msg(50), msg(49)], 'm49')]);
    expect(ids(result)).toEqual(['m50', 'm49']);
    expect(result.pages[0].continuationToken).toBe('m49');
  });

  it('7: does the same when the only shared row arrived after the reconnect', () => {
    const result = resync(data(page([msg(2), msg(1)], 'm1')), [page([msg(50), msg(49)], 'm49')], [msg(50)]);
    expect(ids(result)).toEqual(['m50', 'm49']);
    expect(result.pages[0].continuationToken).toBe('m49');
  });

  it('8: trims rows below the oldest loaded one, with the token at the new last row', () => {
    const result = resync(data(page([msg(10), msg(9)], 'm9')), [page([msg(11), msg(10), msg(9), msg(8)], 'm8')]);
    expect(ids(result)).toEqual(['m11', 'm10', 'm9']);
    expect(result.pages[0].continuationToken).toBe('m9');
  });

  it('9: keeps at most the maximum number of pages, from the newest', () => {
    const rows = Array.from({ length: MESSAGE_MAX_PAGES + 1 }, (_, i) => msg(1000 - i));
    const answer = rows.map((m) => page([m], m.id));
    const result = resync(data(page([rows[rows.length - 1]])), answer);
    expect(result.pages).toHaveLength(MESSAGE_MAX_PAGES);
    expect(result.pageParams).toHaveLength(MESSAGE_MAX_PAGES);
    expect(result.pages[0].messages[0].id).toBe('m1000');
  });

  it('9: handles an empty channel, and an emptied one', () => {
    expect(resync(data(page([])), [page([])])).toEqual(data(page([])));
    expect(ids(resync(data(page([])), [page([msg(1)])]))).toEqual(['m1']);
    expect(resync(data(page([msg(2), msg(1)])), [page([])])).toEqual(data(page([])));
  });
});

describe('mergeThreadResync', () => {
  const replies = (...ns: number[]) => ns.map((n) => msg(n)) as unknown as ThreadRepliesResponseDto['replies'];

  it('of a fully loaded thread, when the answer stopped short, keeps the replies past it and its token', () => {
    const merged = mergeThreadResync({ replies: replies(1, 2, 5, 6) }, [
      { replies: replies(1), continuationToken: 'm1' },
      { replies: replies(3, 4), continuationToken: 'm4' },
    ]);
    // m2 is within what was read and not in it: deleted. m5 and m6 are past it: kept.
    expect(merged.replies.map((m) => m.id)).toEqual(['m1', 'm3', 'm4', 'm5', 'm6']);
    expect(merged.continuationToken).toBe('m4');
  });
});
