import { Prisma } from '@prisma/client';
import * as request from 'supertest';
import { lockUserForMembership } from '../src/channels/channel-lock.util';
import { MembershipService } from '../src/membership/membership.service';
import { authzFixture, AuthzFixture, unique } from './helpers/authz-fixture';
import { loginUser, registerUser } from './helpers/e2e-app';
import { lockHarness } from './helpers/lock-harness';

/**
 * What a ban or a deletion does to invites, also while an invite is being used
 * at the same moment: the test holds a row, queues the requests behind it in a
 * chosen order, then lets go.
 */
describe('Invites follow their account and community (e2e)', () => {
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

  const publicPage = (code: string) =>
    f.http().get(`/api/invite/public/${code}`);
  const unbanFrom = (communityId: string, userId: string) =>
    asOwner(f.http().delete(`/api/moderation/ban/${communityId}/${userId}`));
  const uses = async (inviteId: string) =>
    (await f.db.instanceInvite.findUniqueOrThrow({ where: { id: inviteId } }))
      .uses;
  const joinedBy = async (userId: string) =>
    (await f.db.membership.findMany({ where: { userId } }))
      .map((m) => m.communityId)
      .sort();
  const newcomer = async (code: string) => {
    const username = unique('n').replace(/-/g, '').slice(0, 30);
    const res = await signUp(code, username).expect(201);
    return joinedBy((res.body as { id: string }).id);
  };

  /** Every way of using the invite answers as for a code that doesn't exist. */
  async function expectInvalid(code: string) {
    const page = await publicPage(code).expect(404);
    expect(JSON.stringify(page.body)).toContain('This invite link is invalid.');
    await signUp(code).expect(404);
    const user = await account();
    await accept(code, user.bearer).expect(404);
  }

  describe('the account that created them', () => {
    it('banned: its invites are invalid until it is unbanned', async () => {
      const c = await f.community();
      const creator = await account();
      const mine = await invite(creator.id, c.id);
      const serverWide = await invite(creator.id);

      await banAccount(creator.id).expect(200);
      await expectInvalid(mine.code);
      await expectInvalid(serverWide.code);
      expect((await state(mine.id))?.disabled).toBe(false);
      expect(await uses(mine.id)).toBe(0);

      await banAccount(creator.id, false).expect(200);
      await publicPage(mine.code).expect(200);
      expect(await newcomer(mine.code)).toEqual([c.id]);
    });

    it('banned before, with no request made: invalid too', async () => {
      const creator = await account();
      const mine = await invite(creator.id);
      await f.db.user.update({
        where: { id: creator.id },
        data: { banned: true },
      });
      await expectInvalid(mine.code);
    });

    it('deleted: its invites are disabled', async () => {
      const creator = await account();
      const mine = await invite(creator.id);
      await deleteAccount(creator.id).expect(200);
      expect((await state(mine.id))?.disabled).toBe(true);
      await signUp(mine.code).expect(404);
    });

    it('none: the invite works', async () => {
      const c = await f.community();
      const orphan = await invite(null, c.id);
      expect(await newcomer(orphan.code)).toEqual([c.id]);
    });
  });

  describe('a community ban of the creator', () => {
    it('closes that community to their invites, and lifting it reopens it', async () => {
      const a = await f.community();
      const b = await f.community();
      const creator = await member(a.id);
      const only = await invite(creator.id, a.id);
      const both = await invite(creator.id, a.id, b.id);
      const serverWide = await invite(creator.id);

      await banFrom(a.id, creator.id).expect(200);
      // Made while banned
      const later = await invite(creator.id, a.id);

      await expectInvalid(only.code);
      await expectInvalid(later.code);
      expect(await newcomer(both.code)).toEqual([b.id]);
      expect(await newcomer(serverWide.code)).toEqual([]);
      const user = await account();
      await accept(both.code, user.bearer).expect(200);
      expect(await joinedBy(user.id)).toEqual([b.id]);
      expect(await state(both.id)).toEqual({
        disabled: false,
        names: [a.id, b.id].sort(),
      });

      await unbanFrom(a.id, creator.id).expect(200);
      expect(await newcomer(only.code)).toEqual([a.id]);
      expect(await newcomer(both.code)).toEqual([a.id, b.id].sort());
    });

    it('a ban that ran out leaves the invite working', async () => {
      const a = await f.community();
      const creator = await member(a.id);
      const only = await invite(creator.id, a.id);
      await banFrom(a.id, creator.id).expect(200);
      await f.db.communityBan.updateMany({
        where: { communityId: a.id, userId: creator.id },
        data: { expiresAt: new Date(Date.now() - 1000) },
      });
      await publicPage(only.code).expect(200);
      expect(await newcomer(only.code)).toEqual([a.id]);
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
      expect(await newcomer(only.code)).toEqual([a.id]);
    });
  });

  it('spends no use when the user is banned from everything left to join', async () => {
    const a = await f.community();
    const user = await member(a.id);
    await banFrom(a.id, user.id).expect(200);
    const one = await invite(f.id.owner, a.id);
    const res = await accept(one.code, user.bearer).expect(200);
    expect(JSON.stringify(res.body)).toContain('banned');
    expect(await uses(one.id)).toBe(0);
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

    /** A ban written but not yet committed: `use` has to wait for it. */
    async function behindBan(
      ban: (tx: Prisma.TransactionClient) => Promise<unknown>,
      use: () => request.Test,
    ) {
      const gate = hold(ban);
      await gate.locked;
      const used = start(use());
      await waitBlocked(1);
      await gate.release();
      return used;
    }
    const accountBan = (userId: string) => (tx: Prisma.TransactionClient) =>
      tx.user.update({ where: { id: userId }, data: { banned: true } });
    const communityBan =
      (communityId: string, userId: string) =>
      async (tx: Prisma.TransactionClient) => {
        await lockUserForMembership(tx, userId);
        await tx.communityBan.create({
          data: { communityId, userId, moderatorId: f.id.owner },
        });
      };

    it('a sign-up waits for an account ban under way', async () => {
      const creator = await account();
      const mine = await invite(creator.id);
      const res = await behindBan(accountBan(creator.id), () =>
        signUp(mine.code),
      );
      expect(res.status).toBe(404);
      expect(await uses(mine.id)).toBe(0);
    });

    it('a sign-up and an accept wait for a community ban under way', async () => {
      const a = await f.community();
      const b = await f.community();
      const creator = await member(a.id);
      const only = await invite(creator.id, a.id);
      const res = await behindBan(communityBan(a.id, creator.id), () =>
        signUp(only.code),
      );
      expect(res.status).toBe(404);

      const other = await member(b.id);
      const redeemer = await account();
      const both = await invite(other.id, a.id, b.id);
      const accepted = await behindBan(communityBan(b.id, other.id), () =>
        accept(both.code, redeemer.bearer),
      );
      expect(accepted.status).toBe(200);
      expect(await joinedBy(redeemer.id)).toEqual([a.id]);
    });

    it('spends no use when the one community left to join closes meanwhile', async () => {
      const a = await f.community();
      const b = await f.community();
      const creator = await member(a.id);
      const redeemer = await member(b.id);
      const both = await invite(creator.id, a.id, b.id);

      const res = await behindBan(communityBan(a.id, creator.id), () =>
        accept(both.code, redeemer.bearer),
      );

      expect(res.status).toBe(200);
      expect(await joinedBy(redeemer.id)).toEqual([b.id]);
      expect(await uses(both.id)).toBe(0);
    });

    it.each([
      ['account ban', (_c: string, id: string) => banAccount(id)],
      ['community ban', (c: string, id: string) => banFrom(c, id)],
      ['account deletion', (_c: string, id: string) => deleteAccount(id)],
    ])('a sign-up under way goes first: %s', async (_name, remove) => {
      const a = await f.community();
      const creator = await member(a.id);
      const one = await invite(creator.id, a.id);
      const [used, removed] = await inOrder(
        one.id,
        () => signUp(one.code),
        () => remove(a.id, creator.id),
      );
      expect([used.status, removed.status]).toEqual([201, 200]);
      await signUp(one.code).expect(404);
    });

    it('an account deletion under way goes first: the sign-up is refused', async () => {
      const creator = await account();
      const one = await invite(creator.id);
      const [gone, refused] = await inOrder(
        one.id,
        () => deleteAccount(creator.id),
        () => signUp(one.code),
      );
      expect([gone.status, refused.status]).toEqual([200, 404]);
    });

    it('deleting a community and then a member who invited to it', async () => {
      const a = await f.community();
      const creator = await member(a.id);
      await invite(creator.id, a.id);
      const group = await f.db.aliasGroup.create({
        data: { communityId: a.id, name: unique('group') },
      });
      const gate = hold(
        (tx) =>
          tx.$queryRaw`SELECT 1 FROM "AliasGroup" WHERE "id" = ${group.id} FOR UPDATE`,
      );
      await gate.locked;
      const community = start(deleteCommunity(a.id));
      await waitBlocked(1);
      const user = start(deleteAccount(creator.id));
      await waitBlocked(2);
      await gate.release();

      expect((await community).status).toBeLessThan(300);
      expect((await user).status).toBe(200);
      expect(await f.db.user.count({ where: { id: creator.id } })).toBe(0);
    });

    it('deleting a community and an account that invited to it and left', async () => {
      const a = await f.community();
      const creator = await member(a.id);
      await invite(creator.id, a.id);
      await banFrom(a.id, creator.id).expect(200);
      const group = await f.db.aliasGroup.create({
        data: { communityId: a.id, name: unique('group') },
      });
      const gate = hold(
        (tx) =>
          tx.$queryRaw`SELECT 1 FROM "AliasGroup" WHERE "id" = ${group.id} FOR UPDATE`,
      );
      await gate.locked;
      const community = start(deleteCommunity(a.id));
      await waitBlocked(1);
      const user = start(deleteAccount(creator.id));
      await waitBlocked(2);
      await gate.release();

      expect((await community).status).toBeLessThan(300);
      expect((await user).status).toBe(200);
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

  it('signs up many people with one invite at once', async () => {
    const c = await f.community();
    const one = await invite(f.id.owner, c.id);
    const statuses = await Promise.all(
      Array.from({ length: 60 }, () =>
        signUp(one.code, unique('m').replace(/-/g, '').slice(0, 30)).then(
          (res) => res.status,
        ),
      ),
    );
    expect(statuses.filter((status) => status !== 201)).toEqual([]);
    expect(await uses(one.id)).toBe(60);
  });

  it('joins the other communities when one is deleted meanwhile', async () => {
    const a = await f.community();
    const b = await f.community();
    const both = await invite(f.id.owner, a.id, b.id);
    const user = await account();
    const memberships = f.app.get(MembershipService);
    const create = memberships.create.bind(
      memberships,
    ) as MembershipService['create'];
    // Between the use of the invite and the join
    const spy = jest
      .spyOn(memberships, 'create')
      .mockImplementation(async (dto, actorId) => {
        if (dto.communityId === a.id) {
          expect((await deleteCommunity(a.id)).status).toBeLessThan(300);
        }
        return create(dto, actorId);
      });
    try {
      const res = await accept(both.code, user.bearer).expect(200);
      expect(res.body).toMatchObject({ joined: [{ id: b.id }] });
      expect(await joinedBy(user.id)).toEqual([b.id]);
    } finally {
      spy.mockRestore();
    }
  });

  it('answers a code with a control character as unknown', async () => {
    const user = await account();
    for (const code of ['abc%00', '%00', 'ab%1Fc']) {
      await publicPage(code).expect(404);
      await accept(code, user.bearer).expect(404);
      await asOwner(f.http().get(`/api/invite/${code}`)).expect(200);
      await asOwner(f.http().delete(`/api/invite/${code}`)).expect(404);
    }
    await signUp('abc\0').expect(404);
  });

  it('refuses an invite code longer than 64 characters', async () => {
    const res = await signUp('x'.repeat(65)).expect(400);
    expect(JSON.stringify(res.body)).toContain('code');
  });
});
