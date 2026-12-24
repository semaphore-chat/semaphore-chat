import { authzFixture, AuthzFixture, unique } from './helpers/authz-fixture';

/** What an ordinary member can do with their own channel memberships. */
describe('Own channel memberships (e2e)', () => {
  const names = ['owner', 'member', 'other'] as const;
  let f: AuthzFixture<(typeof names)[number]>;

  async function scene() {
    const c = await f.community();
    await f.join(c.id, 'member', 'other');
    const channel = await f.db.channel.create({
      data: {
        name: unique('private'),
        communityId: c.id,
        type: 'TEXT',
        position: 5,
        isPrivate: true,
      },
    });
    await f.db.channelMembership.createMany({
      data: [
        { userId: f.id.member, channelId: channel.id },
        { userId: f.id.other, channelId: channel.id },
      ],
    });
    return { community: c, channelId: channel.id };
  }

  const memberIds = async (channelId: string) =>
    (await f.db.channelMembership.findMany({ where: { channelId } }))
      .map((m) => m.userId)
      .sort();

  const as = (who: (typeof names)[number]) => ({
    get: (url: string) => f.http().get(url).set('Authorization', f.bearer(who)),
    delete: (url: string) =>
      f.http().delete(url).set('Authorization', f.bearer(who)),
  });

  beforeAll(async () => {
    f = await authzFixture('cms', names);
  });

  afterAll(async () => {
    await f.app.close();
  });

  it.each(['my', 'own id'])(
    'members can list their own memberships (%s)',
    async (route) => {
      const { channelId } = await scene();
      const path = route === 'my' ? 'my' : `user/${f.id.member}`;

      const res = await as('member')
        .get(`/api/channel-membership/${path}`)
        .expect(200);

      const rows = res.body as { userId: string; channelId: string }[];
      expect(rows.map((r) => r.channelId)).toContain(channelId);
      expect(rows.every((r) => r.userId === f.id.member)).toBe(true);
    },
  );

  it("members cannot list someone else's memberships", async () => {
    await scene();

    await as('member')
      .get(`/api/channel-membership/user/${f.id.other}`)
      .expect(403);
  });

  it('members can leave a private channel, and only they are removed', async () => {
    const { channelId } = await scene();

    await as('member')
      .delete(`/api/channel-membership/leave/${channelId}`)
      .expect(204);

    expect(await memberIds(channelId)).toEqual([f.id.other]);
    await as('member')
      .delete(`/api/channel-membership/leave/${channelId}`)
      .expect(404);
  });

  it('members cannot remove someone else', async () => {
    const { channelId } = await scene();

    await as('member')
      .delete(`/api/channel-membership/channel/${channelId}/user/${f.id.other}`)
      .expect(403);

    expect(await memberIds(channelId)).toHaveLength(2);
  });

  it('leaving a public channel is refused', async () => {
    const { community } = await scene();

    await as('member')
      .delete(`/api/channel-membership/leave/${community.generalChannel}`)
      .expect(403);
  });
});
