import { randomUUID } from 'crypto';
import { authzFixture, AuthzFixture } from './helpers/authz-fixture';

/** Adding several people to a group DM at once. */
describe('Group DM members (e2e)', () => {
  const names = ['owner', 'creator', 'first', 'second', 'a', 'c'] as const;
  let f: AuthzFixture<(typeof names)[number]>;

  beforeAll(async () => {
    f = await authzFixture('dma', names);
  });

  afterAll(async () => {
    await f.app.close();
  });

  it('adds everyone who exists, whatever else the list names', async () => {
    const creator = f.bearer('creator');
    const group = await f
      .http()
      .post('/api/direct-messages')
      .set('Authorization', creator)
      .send({ userIds: [f.id.first, f.id.second], isGroup: true })
      .expect(201);
    const groupId = (group.body as { id: string }).id;

    await f
      .http()
      .post(`/api/direct-messages/${groupId}/members`)
      .set('Authorization', creator)
      // Already in the group, unknown, and named twice
      .send({
        userIds: [f.id.a, f.id.first, randomUUID(), f.id.c, f.id.c],
      })
      .expect(201);

    const members = await f.db.directMessageGroupMember.findMany({
      where: { groupId },
    });
    expect(members.map((m) => m.userId).sort()).toEqual(
      [f.id.creator, f.id.first, f.id.second, f.id.a, f.id.c].sort(),
    );
  });
});
