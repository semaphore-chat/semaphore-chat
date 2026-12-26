import * as request from 'supertest';
import { authzFixture, AuthzFixture, unique } from './helpers/authz-fixture';
import { loginUser, registerUser } from './helpers/e2e-app';
import { lockHarness } from './helpers/lock-harness';

/**
 * What a ban or a deletion does to invites, also while an invite is being used
 * at the same moment: the test holds the invite's row, queues the two requests
 * behind it in a chosen order, then lets go.
 */
describe('Invites end with their account or community (e2e)', () => {
  let f: AuthzFixture<'owner'>;
  const { hold, waitBlocked } = lockHarness(() => f.db);
  const password = 'Password123!';

  beforeAll(async () => {
    f = await authzFixture('ilc', ['owner'] as const);
  });

  afterAll(async () => {
    await f.app.close();
  });

  const asOwner = (req: request.Test) =>
    req.set('Authorization', f.bearer('owner'));
  const start = (req: request.Test) => req.then((res) => res);

  async function account() {
    const username = unique('u').replace(/-/g, '').slice(0, 30);
    const { id } = await registerUser(f.app, { username, password });
    const { accessToken } = await loginUser(f.app, username, password);
    return { id, username, bearer: `Bearer ${accessToken}` };
  }

  async function invite(createdById: string | null, ...communities: string[]) {
    const code = unique('code');
    return f.db.instanceInvite.create({
      data: {
        code,
        createdById,
        defaultCommunities: {
          create: communities.map((communityId) => ({ communityId })),
        },
      },
    });
  }

  /** The invite's state: null once deleted, else what it names and whether it is off. */
  async function state(inviteId: string) {
    const row = await f.db.instanceInvite.findUnique({
      where: { id: inviteId },
      include: { defaultCommunities: true },
    });
    return (
      row && {
        disabled: row.disabled,
        names: row.defaultCommunities.map((c) => c.communityId).sort(),
      }
    );
  }

  const signUp = (code: string, username = `n${Date.now()}${Math.random()}`) =>
    f
      .http()
      .post('/api/users')
      .send({
        code,
        username: username.replace('.', '').slice(0, 30),
        password,
      });

  const banAccount = (userId: string, banned = true) =>
    asOwner(f.http().patch(`/api/users/admin/${userId}/ban`)).send({ banned });
  const deleteAccount = (userId: string) =>
    asOwner(f.http().delete(`/api/users/admin/${userId}`));
  const banFrom = (communityId: string, userId: string) =>
    asOwner(f.http().post(`/api/moderation/ban/${communityId}/${userId}`)).send(
      {},
    );
  const deleteCommunity = (communityId: string) =>
    asOwner(f.http().delete(`/api/community/${communityId}`));
  const accept = (code: string, bearer: string) =>
    f.http().post(`/api/invite/${code}/accept`).set('Authorization', bearer);

  async function member(communityId: string) {
    const user = await account();
    await asOwner(f.http().post('/api/membership'))
      .send({ userId: user.id, communityId })
      .expect(201);
    return user;
  }

  describe('the account that created them', () => {
    it('banned: its invites are disabled and stay so after unbanning', async () => {
      const c = await f.community();
      const creator = await account();
      const mine = await invite(creator.id, c.id);
      const serverWide = await invite(creator.id);
      const theirs = await invite(f.id.owner, c.id);

      await banAccount(creator.id).expect(200);
      expect((await state(mine.id))?.disabled).toBe(true);
      expect((await state(serverWide.id))?.disabled).toBe(true);
      expect((await state(theirs.id))?.disabled).toBe(false);

      await banAccount(creator.id, false).expect(200);
      expect((await state(mine.id))?.disabled).toBe(true);
      await signUp(mine.code).expect(404);
    });

    it('deleted: its invites are disabled', async () => {
      const creator = await account();
      const mine = await invite(creator.id);
      await deleteAccount(creator.id).expect(200);
      expect((await state(mine.id))?.disabled).toBe(true);
      await signUp(mine.code).expect(404);
    });
  });

  describe('a community ban of the creator', () => {
    it('disables invites naming only that community and takes it out of the others', async () => {
      const a = await f.community();
      const b = await f.community();
      const creator = await member(a.id);
      const only = await invite(creator.id, a.id);
      const both = await invite(creator.id, a.id, b.id);
      const elsewhere = await invite(creator.id, b.id);
      const theirs = await invite(f.id.owner, a.id);

      await banFrom(a.id, creator.id).expect(200);

      expect(await state(only.id)).toEqual({ disabled: true, names: [a.id] });
      expect(await state(both.id)).toEqual({ disabled: false, names: [b.id] });
      expect((await state(elsewhere.id))?.disabled).toBe(false);
      expect(await state(theirs.id)).toEqual({
        disabled: false,
        names: [a.id],
      });
    });

    it('a kick and a role change leave invites alone', async () => {
      const a = await f.community();
      const creator = await member(a.id);
      const only = await invite(creator.id, a.id);
      await asOwner(f.http().post(`/api/roles/community/${a.id}/assign`))
        .send({ userId: creator.id, roleId: a.modRole })
        .expect(204);
      await asOwner(f.http().post(`/api/moderation/kick/${a.id}/${creator.id}`))
        .send({})
        .expect(200);
      expect(await state(only.id)).toEqual({ disabled: false, names: [a.id] });
    });
  });

  describe('a deleted community', () => {
    it.each([
      ['by its owner', (id: string) => deleteCommunity(id)],
      [
        'by an instance admin',
        (id: string) => asOwner(f.http().delete(`/api/community/admin/${id}`)),
      ],
    ])(
      '%s: deletes the invites naming only it and no others',
      async (_name, remove) => {
        const a = await f.community();
        const b = await f.community();
        const only = await invite(f.id.owner, a.id);
        const both = await invite(f.id.owner, a.id, b.id);
        const serverWide = await invite(f.id.owner);

        const res = await remove(a.id);
        expect(res.status).toBeLessThan(300);

        expect(await state(only.id)).toBeNull();
        expect(await state(both.id)).toEqual({
          disabled: false,
          names: [b.id],
        });
        expect(await state(serverWide.id)).toEqual({
          disabled: false,
          names: [],
        });
      },
    );
  });

  describe('used at the same moment', () => {
    const holdInvite = async (inviteId: string) => {
      const gate = hold(
        (tx) =>
          tx.$queryRaw`SELECT 1 FROM "InstanceInvite" WHERE "id" = ${inviteId} FOR UPDATE`,
      );
      await gate.locked;
      return gate;
    };

    /** Queue `first` and then `second` behind the invite's row. */
    async function inOrder(
      inviteId: string,
      first: () => request.Test,
      second: () => request.Test,
    ) {
      const gate = await holdInvite(inviteId);
      const one = start(first());
      await waitBlocked(1);
      const two = start(second());
      await waitBlocked(2);
      await gate.release();
      return [await one, await two] as const;
    }

    it.each([
      ['ban', (id: string) => banAccount(id), 200],
      ['deletion', (id: string) => deleteAccount(id), 200],
    ])(
      'account %s and a sign-up, in either order',
      async (_name, remove, ok) => {
        const first = await account();
        const one = await invite(first.id);
        const [used, removed] = await inOrder(
          one.id,
          () => signUp(one.code),
          () => remove(first.id),
        );
        expect([used.status, removed.status]).toEqual([201, ok]);
        expect((await state(one.id))?.disabled).toBe(true);

        const later = await account();
        const two = await invite(later.id);
        const [gone, refused] = await inOrder(
          two.id,
          () => remove(later.id),
          () => signUp(two.code),
        );
        expect(gone.status).toBe(ok);
        expect(refused.status).toBe(404);
        expect((await state(two.id))?.disabled).toBe(true);
      },
    );

    it('community ban before an accept: the community is not joined', async () => {
      const a = await f.community();
      const b = await f.community();
      const creator = await member(a.id);
      const redeemer = await account();
      const both = await invite(creator.id, a.id, b.id);

      const [banned, accepted] = await inOrder(
        both.id,
        () => banFrom(a.id, creator.id),
        () => accept(both.code, redeemer.bearer),
      );

      expect(banned.status).toBe(200);
      expect(accepted.status).toBeLessThan(300);
      const joined = await f.db.membership.findMany({
        where: { userId: redeemer.id },
      });
      expect(joined.map((m) => m.communityId)).toEqual([b.id]);
    });

    it('community ban before a sign-up: the community is not joined', async () => {
      const a = await f.community();
      const creator = await member(a.id);
      const only = await invite(creator.id, a.id);

      const [banned, signedUp] = await inOrder(
        only.id,
        () => banFrom(a.id, creator.id),
        () => signUp(only.code),
      );

      expect(banned.status).toBe(200);
      expect(signedUp.status).toBe(404);
    });

    it('community deletion after a sign-up began, and before one', async () => {
      const a = await f.community();
      const used = await invite(f.id.owner, a.id);
      const [signedUp, deleted] = await inOrder(
        used.id,
        () => signUp(used.code),
        () => deleteCommunity(a.id),
      );
      expect(signedUp.status).toBe(201);
      expect(deleted.status).toBeLessThan(300);
      expect(await state(used.id)).toBeNull();

      const b = await f.community();
      const late = await invite(f.id.owner, b.id);
      const [gone, refused] = await inOrder(
        late.id,
        () => deleteCommunity(b.id),
        () => signUp(late.code),
      );
      expect(gone.status).toBeLessThan(300);
      expect(refused.status).toBe(404);
      expect(await state(late.id)).toBeNull();
    });

    it.each(['the accept', 'the deletion'])(
      'an account accepting its own invite while being deleted (%s first)',
      async (which) => {
        const c = await f.community();
        const creator = await account();
        const own = await invite(creator.id, c.id);
        const use = () => accept(own.code, creator.bearer);
        const remove = () => deleteAccount(creator.id);
        const results = await inOrder(
          own.id,
          ...((which === 'the accept' ? [use, remove] : [remove, use]) as [
            typeof use,
            typeof use,
          ]),
        );
        for (const res of results) expect(res.status).toBeLessThan(500);
        expect(await f.db.user.count({ where: { id: creator.id } })).toBe(0);
        expect((await state(own.id))?.disabled).toBe(true);
      },
    );
  });

  it('refuses an invite code longer than 64 characters', async () => {
    const res = await signUp('x'.repeat(65)).expect(400);
    expect(JSON.stringify(res.body)).toContain('code');
  });
});
