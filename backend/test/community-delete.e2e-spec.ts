import { authzFixture, AuthzFixture } from './helpers/authz-fixture';

/**
 * A second `DELETE /community/:id`, which a client sends when the first one did
 * not answer in time. The web reads these answers as "it is gone already".
 */
describe('Deleting a community twice (e2e)', () => {
  const names = ['owner', 'admin'] as const;
  let f: AuthzFixture<(typeof names)[number]>;

  beforeAll(async () => {
    f = await authzFixture('cd', names);
  });

  afterAll(async () => {
    await f.app.close();
  });

  it.each([
    ['owner', 404],
    ['admin', 403],
  ] as const)('answers the %s %i the second time', async (who, again) => {
    const c = await f.community();
    await f.join(c.id, 'admin');
    await f.give(c.id, 'admin', c.adminRole);
    const remove = () =>
      f
        .http()
        .delete(`/api/community/${c.id}`)
        .set('Authorization', f.bearer(who));

    await remove().expect(204);
    await remove().expect(again);
  });
});
