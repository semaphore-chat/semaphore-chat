import { randomUUID } from 'crypto';
import { authzFixture, AuthzFixture, unique } from './helpers/authz-fixture';

/** A notification level can be set for the channels you can see. */
describe('Channel notification overrides (e2e)', () => {
  const names = ['owner', 'member'] as const;
  let f: AuthzFixture<(typeof names)[number]>;

  const setLevel = (channelId: string) =>
    f
      .http()
      .put(`/api/notifications/channels/${channelId}/override`)
      .set('Authorization', f.bearer('member'))
      .send({ level: 'all' });

  const stored = (channelId: string) =>
    f.db.channelNotificationOverride.count({ where: { channelId } });

  beforeAll(async () => {
    f = await authzFixture('cno', names);
  });

  afterAll(async () => {
    await f.app.close();
  });

  it('is stored for a channel you can see', async () => {
    const c = await f.community();
    await f.join(c.id, 'member');

    await setLevel(c.generalChannel).expect(200);

    expect(await stored(c.generalChannel)).toBe(1);
  });

  it('answers 404 for a channel you cannot see or that does not exist', async () => {
    const c = await f.community();
    await f.join(c.id, 'member');
    const hidden = await f.db.channel.create({
      data: {
        name: unique('hidden'),
        communityId: c.id,
        type: 'TEXT',
        position: 5,
        isPrivate: true,
      },
    });

    await setLevel(hidden.id).expect(404);
    await setLevel(randomUUID()).expect(404);

    expect(await stored(hidden.id)).toBe(0);
  });
});
