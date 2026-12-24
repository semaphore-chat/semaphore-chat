import { Prisma } from '@prisma/client';
import { lastDmMessageIdsQuery } from '@/direct-messages/last-message.query';
import { authzFixture, AuthzFixture } from './helpers/authz-fixture';

/**
 * The DM list shows each conversation's newest message. It reads one message per
 * conversation, however long the histories are.
 */
describe('DM list last message (e2e)', () => {
  const names = ['alice', 'bob', 'cara', 'dan', 'eve'] as const;
  type Who = (typeof names)[number];
  let f: AuthzFixture<Who>;
  const group = {} as Record<'long' | 'empty' | 'files' | 'deleted', string>;
  let longNewest: string;
  let filesNewest: string;
  let deletedNewest: string;

  const HISTORY = 3000;

  const openDm = async (other: Who) =>
    (
      (
        await f
          .http()
          .post('/api/direct-messages')
          .set('Authorization', f.bearer('alice'))
          .send({ userIds: [f.id[other]] })
          .expect(201)
      ).body as { id: string }
    ).id;

  const seed = async (
    groupId: string,
    sentAt: Date,
    extra: { text?: string; deletedAt?: Date } = {},
  ) =>
    (
      await f.db.message.create({
        data: {
          authorId: f.id.alice,
          directMessageGroupId: groupId,
          sentAt,
          deletedAt: extra.deletedAt,
          spans: extra.text
            ? {
                create: [{ position: 0, type: 'PLAINTEXT', text: extra.text }],
              }
            : undefined,
        },
      })
    ).id;

  const at = (seconds: number) => new Date(Date.UTC(2026, 0, 1, 0, 0, seconds));

  beforeAll(async () => {
    f = await authzFixture('dml', names);
    const c = await f.community();
    await f.join(c.id, 'bob', 'cara', 'dan', 'eve');

    group.long = await openDm('bob');
    group.empty = await openDm('cara');
    group.files = await openDm('dan');
    group.deleted = await openDm('eve');

    await f.db.message.createMany({
      data: Array.from({ length: HISTORY }, (_, i) => ({
        authorId: f.id.bob,
        directMessageGroupId: group.long,
        sentAt: at(i),
      })),
    });
    longNewest = await seed(group.long, at(HISTORY + 10), { text: 'newest' });

    await seed(group.files, at(1), { text: 'older' });
    filesNewest = await seed(group.files, at(HISTORY + 20)); // no spans

    await seed(group.deleted, at(1), { text: 'older' });
    deletedNewest = await seed(group.deleted, at(2), {
      text: 'removed',
      deletedAt: at(3),
    });

    await f.db.$executeRawUnsafe('ANALYZE "Message"');
  });

  afterAll(async () => {
    await f.app.close();
  });

  const list = async () =>
    (
      await f
        .http()
        .get('/api/direct-messages')
        .set('Authorization', f.bearer('alice'))
        .expect(200)
    ).body as {
      id: string;
      lastMessage: { id: string; spans: unknown[] } | null;
    }[];

  it('shows the newest message of each conversation, newest activity first', async () => {
    const dms = await list();
    const byId = new Map(dms.map((dm) => [dm.id, dm.lastMessage]));

    expect(byId.get(group.long)?.id).toBe(longNewest);
    expect(byId.get(group.long)?.spans).toHaveLength(1);
    expect(byId.get(group.files)?.id).toBe(filesNewest);
    expect(byId.get(group.files)?.spans).toEqual([]);
    expect(byId.get(group.empty)).toBeNull();
    // A soft-deleted newest message is still the one picked, as before
    expect(byId.get(group.deleted)?.id).toBe(deletedNewest);
    // The empty conversation was only just opened, so it counts as the latest
    expect(dms.map((dm) => dm.id)).toEqual([
      group.empty,
      group.files,
      group.long,
      group.deleted,
    ]);
  });

  it('loads one message per conversation, not the histories', async () => {
    const findMany = jest.spyOn(f.db.message, 'findMany');
    await list();

    const loaded = await Promise.all(
      findMany.mock.results.map((result) => result.value as Promise<unknown[]>),
    );
    // One for each conversation that has messages
    expect(loaded.flat()).toHaveLength(3);
    findMany.mockRestore();
  });

  it('reads one row per conversation through the index', async () => {
    type Node = {
      'Relation Name'?: string;
      'Index Name'?: string;
      'Actual Rows': number;
      'Actual Loops': number;
      'Rows Removed by Filter'?: number;
      Plans?: Node[];
    };
    const [{ 'QUERY PLAN': plan }] = await f.db.$queryRaw<
      { 'QUERY PLAN': { Plan: Node }[] }[]
    >(
      Prisma.sql`EXPLAIN (ANALYZE, FORMAT JSON) ${lastDmMessageIdsQuery(Object.values(group))}`,
    );
    const walk = (node: Node): Node[] => [
      node,
      ...(node.Plans ?? []).flatMap(walk),
    ];
    const scans = walk(plan[0].Plan).filter(
      (node) => node['Relation Name'] === 'Message',
    );

    expect(scans.map((s) => s['Index Name'])).toEqual([
      'Message_directMessageGroupId_sentAt_idx',
    ]);
    const read = scans.reduce(
      (sum, s) =>
        sum +
        (s['Actual Rows'] + (s['Rows Removed by Filter'] ?? 0)) *
          s['Actual Loops'],
      0,
    );
    // Three of the four conversations have messages; one of them has thousands
    expect(Math.round(read)).toBeLessThanOrEqual(4);
  });
});
