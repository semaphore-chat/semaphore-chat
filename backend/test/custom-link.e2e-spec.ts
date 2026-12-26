import { randomUUID } from 'crypto';
import { RbacActions, RegistrationMode } from '@prisma/client';
import { ErrorCode } from '@semaphore-chat/shared';
import { authzFixture, AuthzFixture, unique } from './helpers/authz-fixture';
import { registerUser, resetDatabase } from './helpers/e2e-app';
import { CustomLinkService } from '@/invite/custom-link.service';
import * as inviteCodes from '@/invite/invite-code.util';
import { lockHarness } from './helpers/lock-harness';

/**
 * A community's custom invite link: who may set, see and remove it, what names
 * it takes, and what opening it grants.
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

  describe('invite codes and names, in any case', () => {
    it('answers the name of a mixed-case invite code as taken', async () => {
      const c = await community();
      const name = freshName();
      await f.db.instanceInvite.create({
        data: { code: name.toUpperCase(), validUntil: new Date(0) },
      });
      const res = await put('admin', c.id, name).expect(409);
      expect(res.body).toMatchObject({
        errorCode: ErrorCode.CUSTOM_LINK_TAKEN,
      });
    });

    it('gives a new invite no code that is a link name', async () => {
      const c = await community();
      const name = freshName();
      await put('admin', c.id, name).expect(200);
      const spy = jest
        .spyOn(inviteCodes, 'generateInviteCode')
        .mockReturnValueOnce(name.toUpperCase());
      try {
        const res = await f
          .http()
          .post('/api/invite')
          .set('Authorization', f.bearer('admin'))
          .send({ communityIds: [c.id] })
          .expect(201);
        expect((res.body as { code: string }).code.toLowerCase()).not.toBe(
          name,
        );
        expect(spy).toHaveBeenCalledTimes(2);
      } finally {
        spy.mockRestore();
      }
    });
  });

  describe('a save while rights are being taken away', () => {
    const { hold, waitBlocked } = lockHarness(() => f.db);

    it.each(['save', 'removal'])(
      'refuses a %s that waited out a ban',
      async (which) => {
        const c = await community();
        const name = freshName();
        await put('admin', c.id, name).expect(200);
        const gate = hold(async (tx) => {
          await tx.userRoles.deleteMany({
            where: { userId: f.id.admin, communityId: c.id },
          });
          await tx.membership.delete({
            where: {
              userId_communityId: { userId: f.id.admin, communityId: c.id },
            },
          });
        });
        await gate.locked;
        const request =
          which === 'save'
            ? put('admin', c.id, freshName())
            : del('admin', c.id);
        const pending = request.then((res) => res);
        await waitBlocked(1);
        await gate.release();
        expect((await pending).status).toBe(403);
        const link = await f.db.communityCustomLink.findUnique({
          where: { communityId: c.id },
        });
        expect(link?.name).toBe(name);
      },
    );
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

  // The server is invite only unless a test says otherwise
  const withMode = async (
    registrationMode: RegistrationMode,
    work: () => Promise<void>,
  ) => {
    await f.db.instanceSettings.updateMany({ data: { registrationMode } });
    try {
      await work();
    } finally {
      await f.db.instanceSettings.updateMany({
        data: { registrationMode: RegistrationMode.INVITE_ONLY },
      });
    }
  };

  async function linked() {
    const c = await community();
    const name = freshName();
    await put('admin', c.id, name).expect(200);
    return { c, name };
  }

  const lookUp = (code: string) => f.http().get(`/api/invite/public/${code}`);
  const accept = (who: Who, code: string) =>
    f
      .http()
      .post(`/api/invite/${code}/accept`)
      .set('Authorization', f.bearer(who));
  const signUp = (code: string, username: string) =>
    f
      .http()
      .post('/api/users')
      .send({ username, password: 'Password123!', code });
  const userNamed = (username: string) =>
    f.db.user.findUnique({ where: { username } });
  const usesOf = async (communityId: string) =>
    (
      await f.db.communityCustomLink.findUniqueOrThrow({
        where: { communityId },
      })
    ).uses;
  const memberships = (userId: string, communityId?: string) =>
    f.db.membership.count({ where: { userId, communityId } });

  describe('opening', () => {
    it.each([
      [RegistrationMode.OPEN, true],
      [RegistrationMode.INVITE_ONLY, false],
      [RegistrationMode.CLOSED, false],
    ])(
      'tells anyone, on a %s server, only the name and count',
      async (mode, allowsSignUp) => {
        const { name } = await linked();
        await withMode(mode, async () => {
          const res = await lookUp(name.toUpperCase()).expect(200);
          expect(res.body).toEqual({
            code: name,
            uses: 0,
            maxUses: null,
            validUntil: null,
            disabled: false,
            createdBy: null,
            allowsSignUp,
          });
        });
      },
    );

    it('says a random invite allows signing up, also when closed', async () => {
      const code = freshName();
      await f.db.instanceInvite.create({ data: { code } });
      await withMode(RegistrationMode.CLOSED, async () => {
        const res = await lookUp(code).expect(200);
        expect(res.body).toMatchObject({ allowsSignUp: true });
      });
    });

    it('is no invite to the paths that manage invites', async () => {
      const { name } = await linked();
      const res = await f
        .http()
        .get(`/api/invite/${name}`)
        .set('Authorization', f.bearer('owner'))
        .expect(200);
      expect(res.body).toEqual({});
      await f
        .http()
        .delete(`/api/invite/${name}`)
        .set('Authorization', f.bearer('owner'))
        .expect(404);
    });
  });

  describe('joining with an account', () => {
    it.each(Object.values(RegistrationMode))(
      'joins exactly that community as a Member on a %s server',
      async (mode) => {
        const { c, name } = await linked();
        const before = await memberships(f.id.outsider);
        await withMode(mode, async () => {
          const res = await accept('outsider', name.toUpperCase()).expect(200);
          expect(res.body).toMatchObject({
            joined: [{ id: c.id }],
            skipped: [],
          });
        });
        expect(await memberships(f.id.outsider)).toBe(before + 1);
        const roles = await f.db.userRoles.findMany({
          where: { userId: f.id.outsider, communityId: c.id },
        });
        expect(roles.map((r) => r.roleId)).toEqual([c.memberRole]);
        expect(await usesOf(c.id)).toBe(1);
      },
    );

    it('counts nothing for a member', async () => {
      const { c, name } = await linked();
      const res = await accept('admin', name).expect(200);
      expect(res.body).toMatchObject({
        joined: [],
        skipped: [{ id: c.id, reason: 'already_member' }],
      });
      expect(await usesOf(c.id)).toBe(0);
    });

    it('skips and does not count a banned account', async () => {
      const { c, name } = await linked();
      await f.db.communityBan.create({
        data: { communityId: c.id, userId: f.id.outsider },
      });
      const res = await accept('outsider', name).expect(200);
      expect(res.body).toMatchObject({
        joined: [],
        skipped: [{ id: c.id, reason: 'banned' }],
      });
      expect(await memberships(f.id.outsider, c.id)).toBe(0);
      expect(await usesOf(c.id)).toBe(0);
    });

    it('stops working when turned off, renamed or deleted', async () => {
      const off = await linked();
      await del('admin', off.c.id).expect(204);
      const renamed = await linked();
      await put('admin', renamed.c.id, freshName()).expect(200);
      const gone = await linked();
      await f
        .http()
        .delete(`/api/community/${gone.c.id}`)
        .set('Authorization', f.bearer('owner'))
        .expect(204);

      for (const { name } of [off, renamed, gone]) {
        await lookUp(name).expect(404);
        await accept('outsider', name).expect(404);
      }
    });

    it('leaves an expired invite refused', async () => {
      const code = freshName();
      await f.db.instanceInvite.create({
        data: { code, validUntil: new Date(0) },
      });
      await accept('outsider', code).expect(404);
      await signUp(code, unique('late')).expect(404);
      await withMode(RegistrationMode.OPEN, async () => {
        await signUp(code, unique('late')).expect(404);
      });
    });
  });

  describe('registering', () => {
    it('is refused on an invite-only server, and no account is made', async () => {
      const { c, name } = await linked();
      const username = unique('walk-in');
      for (const code of [name, name.toUpperCase()]) {
        const res = await signUp(code, username).expect(403);
        expect(res.body).toMatchObject({
          errorCode: ErrorCode.CUSTOM_LINK_NO_SIGN_UP,
          message:
            'This link is for people who already have an account here. Ask someone on this server for an invite link.',
        });
      }
      expect(await userNamed(username)).toBeNull();
      expect(await usesOf(c.id)).toBe(0);
    });

    it('is refused on a closed server before anything is looked up', async () => {
      const { name } = await linked();
      const username = unique('closed');
      const find = jest.spyOn(f.app.get(CustomLinkService), 'findByName');
      await withMode(RegistrationMode.CLOSED, async () => {
        await signUp(name, username).expect(403);
      });
      expect(find).not.toHaveBeenCalled();
      find.mockRestore();
      expect(await userNamed(username)).toBeNull();
    });

    it('makes a Member of exactly that community on an open server', async () => {
      const { c, name } = await linked();
      const username = unique('newcomer');
      await withMode(RegistrationMode.OPEN, async () => {
        await signUp(name.toUpperCase(), username).expect(201);
      });
      const user = (await userNamed(username))!;
      expect(user.role).toBe('USER');
      expect(await memberships(user.id)).toBe(1);
      const roles = await f.db.userRoles.findMany({
        where: { userId: user.id, communityId: c.id },
      });
      expect(roles.map((r) => r.roleId)).toEqual([c.memberRole]);
      expect(await usesOf(c.id)).toBe(1);
    });

    it('makes no account when the link is renamed meanwhile', async () => {
      const { c, name } = await linked();
      const username = unique('raced');
      const service = f.app.get(CustomLinkService);
      const find = service.findByName.bind(
        service,
      ) as CustomLinkService['findByName'];
      const spy = jest
        .spyOn(service, 'findByName')
        .mockImplementationOnce(async (text) => {
          const link = await find(text);
          await f.db.communityCustomLink.update({
            where: { communityId: c.id },
            data: { name: freshName() },
          });
          return link;
        });
      await withMode(RegistrationMode.OPEN, async () => {
        await signUp(name, username).expect(404);
      });
      spy.mockRestore();
      expect(await userNamed(username)).toBeNull();
      expect(await usesOf(c.id)).toBe(0);
    });
  });

  // Last: it empties the database
  describe('on a server with no accounts', () => {
    it('never makes the first account the owner', async () => {
      await resetDatabase(f.app);
      await f.db.instanceSettings.deleteMany();
      await f.db.instanceSettings.create({
        data: { registrationMode: RegistrationMode.OPEN },
      });
      const { id: communityId } = await f.db.community.create({
        data: { name: 'Empty' },
      });
      const name = freshName();
      await f.db.communityCustomLink.create({ data: { communityId, name } });

      const { id } = await registerUser(
        f.app,
        { username: 'first', password: 'Password123!' },
        name,
      );

      const user = await f.db.user.findUniqueOrThrow({ where: { id } });
      expect(user.role).toBe('USER');
      expect(await memberships(id, communityId)).toBe(1);
    });
  });
});
