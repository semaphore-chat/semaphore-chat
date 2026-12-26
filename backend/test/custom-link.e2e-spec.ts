import { randomUUID } from 'crypto';
import { RbacActions, RegistrationMode } from '@prisma/client';
import { ErrorCode } from '@semaphore-chat/shared';
import { authzFixture, AuthzFixture, unique } from './helpers/authz-fixture';

/**
 * A community's custom invite link: who may set, see and remove it, and what
 * names it takes.
 *
 * admin    Community Admin of each test's community
 * editor   Only UPDATE_COMMUNITY there
 * inviter  Only CREATE_INVITE there
 * outsider No membership anywhere
 */
describe('Custom invite links (e2e)', () => {
  const names = ['owner', 'admin', 'editor', 'inviter', 'outsider'] as const;
  type Who = (typeof names)[number];
  let f: AuthzFixture<Who>;

  const url = (communityId: string) => `/api/invite/custom/${communityId}`;
  const get = (who: Who, communityId: string) =>
    f.http().get(url(communityId)).set('Authorization', f.bearer(who));
  const put = (who: Who, communityId: string, name: unknown) =>
    f
      .http()
      .put(url(communityId))
      .set('Authorization', f.bearer(who))
      .send({ name });
  const del = (who: Who, communityId: string) =>
    f.http().delete(url(communityId)).set('Authorization', f.bearer(who));

  /** A community with `admin`, `editor` and `inviter` holding their rights. */
  async function community() {
    const c = await f.community();
    await f.join(c.id, 'admin', 'editor', 'inviter');
    await f.give(c.id, 'admin', c.adminRole);
    const editing = await f.customRole(c.id, 50, [
      RbacActions.UPDATE_COMMUNITY,
    ]);
    const inviting = await f.customRole(c.id, 40, [RbacActions.CREATE_INVITE]);
    await f.give(c.id, 'editor', editing);
    await f.give(c.id, 'inviter', inviting);
    return c;
  }

  const freshName = () => `name-${randomUUID().slice(0, 8)}`;

  beforeAll(async () => {
    f = await authzFixture('cl', names);
  });

  afterAll(async () => {
    await f.app.close();
  });

  describe('names', () => {
    it.each([
      ['2 characters', 'ab'],
      ['33 characters', 'a'.repeat(33)],
      ['a leading hyphen', '-ab'],
      ['a trailing hyphen', 'ab-'],
      ['a double hyphen', 'a--b'],
      ['an accent', 'café'],
      ['an underscore', 'a_bc'],
      ['a space', 'a bc'],
      ['not a string', 1234],
    ])('refuses %s', async (_label, name) => {
      const c = await community();
      await put('admin', c.id, name).expect(400);
      expect(
        await f.db.communityCustomLink.count({ where: { communityId: c.id } }),
      ).toBe(0);
    });

    it.each([
      ['3 characters', 'xyz'],
      ['32 characters', 'b'.repeat(32)],
    ])('takes %s', async (_label, name) => {
      const c = await community();
      const res = await put('admin', c.id, name).expect(200);
      expect(res.body).toMatchObject({ name });
    });

    it('saves capitals in lower case', async () => {
      const c = await community();
      const name = freshName();
      const res = await put('admin', c.id, name.toUpperCase()).expect(200);
      expect(res.body).toMatchObject({ name });
      const row = await f.db.communityCustomLink.findUniqueOrThrow({
        where: { communityId: c.id },
      });
      expect(row.name).toBe(name);
    });

    it.each(['admin', 'semaphore-chat', 'Support'])(
      'answers the reserved name %s as taken',
      async (name) => {
        const c = await community();
        const res = await put('admin', c.id, name).expect(409);
        expect(res.body).toMatchObject({
          errorCode: ErrorCode.CUSTOM_LINK_TAKEN,
          message: 'That name is taken. Try another.',
        });
      },
    );

    it('answers a name that is an invite code as taken', async () => {
      const c = await community();
      const code = freshName();
      await f.db.instanceInvite.create({ data: { code } });
      const res = await put('admin', c.id, code).expect(409);
      expect(res.body).toMatchObject({
        errorCode: ErrorCode.CUSTOM_LINK_TAKEN,
      });
    });
  });

  describe('who may', () => {
    it('is off at first, and says whether people may sign up through it', async () => {
      const c = await community();
      const res = await get('admin', c.id).expect(200);
      expect(res.body).toEqual({
        communityId: c.id,
        name: null,
        uses: 0,
        allowsSignUp: false,
      });

      await f.db.instanceSettings.updateMany({
        data: { registrationMode: RegistrationMode.OPEN },
      });
      try {
        const open = await get('admin', c.id).expect(200);
        expect(open.body).toMatchObject({ allowsSignUp: true });
      } finally {
        await f.db.instanceSettings.updateMany({
          data: { registrationMode: RegistrationMode.INVITE_ONLY },
        });
      }
    });

    it('lets whoever may invite see it, but not set or remove it', async () => {
      const c = await community();
      const name = freshName();
      await put('admin', c.id, name).expect(200);
      const seen = await get('inviter', c.id).expect(200);
      expect(seen.body).toMatchObject({ name });
      await put('inviter', c.id, freshName()).expect(403);
      await del('inviter', c.id).expect(403);
    });

    it('refuses someone who may only edit the community', async () => {
      const c = await community();
      await get('editor', c.id).expect(403);
      await put('editor', c.id, freshName()).expect(403);
      await del('editor', c.id).expect(403);
    });

    it('refuses an outsider and a signed-out caller', async () => {
      const c = await community();
      await get('outsider', c.id).expect(403);
      await put('outsider', c.id, freshName()).expect(403);
      await del('outsider', c.id).expect(403);
      await f.http().get(url(c.id)).expect(401);
      await f.http().put(url(c.id)).send({ name: freshName() }).expect(401);
      await f.http().delete(url(c.id)).expect(401);
    });

    it('lets the server owner do all three without a role', async () => {
      const c = await f.community();
      await put('owner', c.id, freshName()).expect(200);
      await get('owner', c.id).expect(200);
      await del('owner', c.id).expect(204);
    });

    it('404s for a community that does not exist', async () => {
      const id = randomUUID();
      await get('owner', id).expect(404);
      await put('owner', id, freshName()).expect(404);
    });
  });

  describe('claiming, renaming and removing', () => {
    it('gives one name claimed by two communities at once to exactly one', async () => {
      const [a, b] = [await community(), await community()];
      const name = freshName();
      const results = await Promise.all([
        put('owner', a.id, name),
        put('owner', b.id, name),
      ]);
      expect(results.map((r) => r.status).sort()).toEqual([200, 409]);
      expect(results.find((r) => r.status === 409)!.body).toMatchObject({
        errorCode: ErrorCode.CUSTOM_LINK_TAKEN,
      });
    });

    it('answers both of two first saves for one community at once', async () => {
      for (let round = 0; round < 5; round++) {
        const c = await f.community();
        const name = unique('twice');
        const results = await Promise.all([
          put('owner', c.id, name),
          put('owner', c.id, name),
        ]);
        expect(results.map((r) => r.status)).toEqual([200, 200]);
      }
    });

    it('keeps the count on a rename and frees the old name', async () => {
      const [a, b] = [await community(), await community()];
      const [first, second] = [freshName(), freshName()];
      await put('admin', a.id, first).expect(200);
      await f.db.communityCustomLink.update({
        where: { communityId: a.id },
        data: { uses: 7 },
      });
      // The same name again changes nothing
      const same = await put('admin', a.id, first).expect(200);
      expect(same.body).toMatchObject({ name: first, uses: 7 });

      const renamed = await put('admin', a.id, second).expect(200);
      expect(renamed.body).toMatchObject({ name: second, uses: 7 });
      const reused = await put('admin', b.id, first).expect(200);
      expect(reused.body).toMatchObject({ name: first, uses: 0 });
    });

    it('turns off, also when already off, and drops the count', async () => {
      const c = await community();
      const name = freshName();
      await put('admin', c.id, name).expect(200);
      await f.db.communityCustomLink.update({
        where: { communityId: c.id },
        data: { uses: 3 },
      });
      await del('admin', c.id).expect(204);
      await del('admin', c.id).expect(204);
      const off = await get('admin', c.id).expect(200);
      expect(off.body).toMatchObject({ name: null, uses: 0 });
    });

    it('frees the name when the community is deleted', async () => {
      const [a, b] = [await community(), await community()];
      const name = freshName();
      await put('admin', a.id, name).expect(200);
      await f
        .http()
        .delete(`/api/community/${a.id}`)
        .set('Authorization', f.bearer('owner'))
        .expect(204);
      expect(await f.db.communityCustomLink.count({ where: { name } })).toBe(0);
      await put('admin', b.id, name).expect(200);
    });

    it('is not in the invite list', async () => {
      const c = await community();
      const name = freshName();
      await put('admin', c.id, name).expect(200);
      for (const query of ['', `?communityId=${c.id}`]) {
        const res = await f
          .http()
          .get(`/api/invite${query}`)
          .set('Authorization', f.bearer('owner'))
          .expect(200);
        expect(JSON.stringify(res.body)).not.toContain(name);
      }
    });
  });
});
