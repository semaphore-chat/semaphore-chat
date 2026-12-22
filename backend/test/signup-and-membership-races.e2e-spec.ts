import * as fs from 'fs';
import * as path from 'path';
import * as request from 'supertest';
import { Prisma } from '@prisma/client';
import { DatabaseService } from '@/database/database.service';
import { ModerationService } from '@/moderation/moderation.service';
import { WebsocketService } from '@/websocket/websocket.service';
import { RoomName } from '@/common/utils/room-name.util';
import { ServerEvents } from '@semaphore-chat/shared';
import {
  createE2eApp,
  resetDatabase,
  seedInstanceInvite,
  registerUser,
  loginUser,
  E2eApp,
} from './helpers/e2e-app';

/**
 * Sign-ups, private channel creation and member-list inserts that overlap
 * the removal of what they depend on, against real Postgres.
 *
 * Like channel-visibility-races: the test holds a row lock in a transaction
 * of its own, starts the requests, waits until pg_stat_activity shows them
 * blocked (a bounded poll), then releases the lock. Nothing depends on timing.
 */
describe('Sign-up and member-list races (e2e)', () => {
  let app: E2eApp;
  let db: DatabaseService;
  const password = 'Password123!';
  const token: Record<string, string> = {};
  const id: Record<string, string> = {};
  let counter = 0;
  let communityId: string;

  const as = (who: string) => ({
    post: (url: string, body: object = {}) =>
      request(app.getHttpServer())
        .post(url)
        .set('Authorization', `Bearer ${token[who]}`)
        .send(body),
    del: (url: string) =>
      request(app.getHttpServer())
        .delete(url)
        .set('Authorization', `Bearer ${token[who]}`),
    get: (url: string) =>
      request(app.getHttpServer())
        .get(url)
        .set('Authorization', `Bearer ${token[who]}`),
  });

  const start = (req: request.Test) =>
    req.then((res) => ({ status: res.status, body: res.body as unknown }));

  async function newUser(name: string, code?: string) {
    const username = `sam-${name}-${++counter}`;
    const user = await registerUser(app, { username, password }, code);
    token[username] = (await loginUser(app, username, password)).accessToken;
    id[username] = user.id;
    return username;
  }

  async function newCommunity(name: string) {
    const res = await as('owner')
      .post('/api/community', { name, description: 'e2e' })
      .expect(201);
    return (res.body as { id: string }).id;
  }

  async function inviteTo(targetCommunityId: string) {
    const code = `sam-invite-${++counter}`;
    await db.instanceInvite.create({
      data: {
        code,
        defaultCommunities: { create: { communityId: targetCommunityId } },
      },
    });
    return code;
  }

  const signUp = (username: string, code: string) =>
    start(
      request(app.getHttpServer())
        .post('/api/users')
        .send({ code, username, password }),
    );

  async function newAdmin() {
    const who = await newUser('admin');
    await as('owner')
      .post('/api/membership', { userId: id[who], communityId })
      .expect(201);
    const role = await db.role.findFirstOrThrow({
      where: { communityId, name: 'Community Admin' },
    });
    await as('owner')
      .post(`/api/roles/community/${communityId}/assign`, {
        userId: id[who],
        roleId: role.id,
      })
      .expect(204);
    return who;
  }

  function hold(lock: (tx: Prisma.TransactionClient) => Promise<unknown>) {
    let open!: (
      finish?: (tx: Prisma.TransactionClient) => Promise<unknown>,
    ) => void;
    const gate = new Promise<
      ((tx: Prisma.TransactionClient) => Promise<unknown>) | undefined
    >((resolve) => (open = resolve));
    let locked!: () => void;
    const ready = new Promise<void>((resolve) => (locked = resolve));
    const done = db.$transaction(
      async (tx) => {
        await lock(tx);
        locked();
        const finish = await gate;
        await finish?.(tx);
      },
      { timeout: 60_000, maxWait: 10_000 },
    );
    return {
      locked: Promise.race([ready, done]),
      release: (
        finish?: (tx: Prisma.TransactionClient) => Promise<unknown>,
      ) => {
        open(finish);
        return done;
      },
    };
  }

  /** Bounded poll: wait until at least `n` backends wait for a lock. */
  async function waitBlocked(n: number) {
    const deadline = Date.now() + 15_000;
    for (;;) {
      const [{ count }] = await db.$queryRaw<{ count: number }[]>`
        SELECT count(*)::int AS count FROM pg_stat_activity
        WHERE datname = current_database() AND wait_event_type = 'Lock'
          AND pid <> pg_backend_pid()`;
      if (count >= n) return;
      if (Date.now() > deadline) {
        throw new Error(`fewer than ${n} backends blocked on a lock`);
      }
      await new Promise((resolve) => setTimeout(resolve, 20));
    }
  }

  const userRows = (username: string) =>
    db.user.count({ where: { username: username.toLowerCase() } });
  const generalOf = (targetCommunityId: string) =>
    db.channel.findFirstOrThrow({
      where: { communityId: targetCommunityId, name: 'general' },
    });

  beforeAll(async () => {
    app = await createE2eApp();
    db = app.get(DatabaseService);
    await resetDatabase(app);
    await seedInstanceInvite(app);
    await newUser('owner'); // the first user is the instance owner
    token.owner = token[Object.keys(token)[0]];
    id.owner = id[Object.keys(id)[0]];
    communityId = await newCommunity('Sign-up races');
  });

  afterAll(async () => {
    await app.close();
  });

  describe('sign-up through an invite', () => {
    it('overlapping the deletion of the invite community never answers 201 without a user row', async () => {
      const target = await newCommunity('Doomed');
      const code = await inviteTo(target);
      const username = `sam-doomed-${++counter}`;
      // The membership insert needs the community row (foreign key): hold it
      const gate = hold(
        (tx) =>
          tx.$queryRaw`SELECT 1 FROM "Community" WHERE "id" = ${target} FOR UPDATE`,
      );
      await gate.locked;

      const signup = signUp(username, code);
      await waitBlocked(1);
      await gate.release((tx) =>
        tx.community.delete({ where: { id: target } }),
      );

      const res = await signup;
      expect(res.status).not.toBe(201);
      expect(await userRows(username)).toBe(0);
    });

    it("overlapping the Member role's deletion fails and leaves no user row, never a 201", async () => {
      const target = await newCommunity('Role race');
      const code = await inviteTo(target);
      const username = `sam-role-${++counter}`;
      const member = await db.role.findFirstOrThrow({
        where: { communityId: target, name: 'Member' },
      });
      // The role assignment's insert needs the role row (foreign key); the
      // sign-up read the role before this lock was taken. Once the sign-up is
      // blocked there, the role is deleted: that insert fails.
      const gate = hold(
        (tx) =>
          tx.$queryRaw`SELECT 1 FROM "Role" WHERE "id" = ${member.id} FOR UPDATE`,
      );
      await gate.locked;

      const signup = signUp(username, code);
      await waitBlocked(1);
      await gate.release((tx) => tx.role.delete({ where: { id: member.id } }));

      const res = await signup;
      expect(res.status).toBeGreaterThanOrEqual(400);
      expect(await userRows(username)).toBe(0);
    });

    it('overlapping general being hidden leaves the new user on the community but off the hidden channel', async () => {
      const target = await newCommunity('Hidden general');
      const general = await generalOf(target);
      const code = await inviteTo(target);
      const username = `sam-hidden-${++counter}`;
      const gate = hold(
        (tx) =>
          tx.$queryRaw`SELECT 1 FROM "Channel" WHERE "id" = ${general.id} FOR UPDATE`,
      );
      await gate.locked;

      const signup = signUp(username, code);
      await waitBlocked(1);
      await gate.release((tx) =>
        tx.channel.update({
          where: { id: general.id },
          data: { isPrivate: true },
        }),
      );

      // The sign-up is complete; only the hidden channel's list is skipped
      expect((await signup).status).toBe(201);
      const user = await db.user.findFirstOrThrow({
        where: { username: username.toLowerCase() },
      });
      expect(
        await db.membership.count({
          where: { userId: user.id, communityId: target },
        }),
      ).toBe(1);
      expect(
        await db.channelMembership.count({
          where: { channelId: general.id, userId: user.id },
        }),
      ).toBe(0);
    });
  });

  it("creating a private channel overlapping the creator's removal leaves no row and no channel", async () => {
    const admin = await newAdmin();
    const name = `sam-private-${++counter}`;
    // The creating request parks on the unique index: an uncommitted channel
    // of the same name, held by this test (rolled back at the end). The
    // creator's removal then runs to its end, before the request goes on.
    const gate = hold((tx) =>
      tx.channel.create({
        data: { name, communityId, type: 'TEXT', isPrivate: false },
      }),
    );
    await gate.locked;

    const create = start(
      as(admin).post('/api/channels', {
        name,
        communityId,
        type: 'TEXT',
        isPrivate: true,
      }),
    );
    await waitBlocked(1);
    await as('owner')
      .del(`/api/membership/community/${communityId}/user/${id[admin]}`)
      .expect(204);
    await gate
      .release(() => Promise.reject(new Error('roll back')))
      .catch(() => undefined);

    expect((await create).status).toBe(403);
    expect(await db.channel.count({ where: { communityId, name } })).toBe(0);
    expect(
      await db.channelMembership.count({ where: { userId: id[admin] } }),
    ).toBe(0);
  });

  it('adding someone to a private channel overlapping the deletion of their account answers cleanly, with no deadlock', async () => {
    const victim = await newUser('victim');
    await as('owner')
      .post('/api/membership', { userId: id[victim], communityId })
      .expect(201);
    const channel = await db.channel.create({
      data: {
        name: `sam-deadlock-${++counter}`,
        communityId,
        type: 'TEXT',
        isPrivate: true,
      },
    });
    // Park the add before it takes the membership lock, so that the deletion
    // can lock the user row first (the order that used to deadlock)
    const gate = hold(
      (tx) =>
        tx.$queryRaw`SELECT 1 FROM "Membership" WHERE "userId" = ${id[victim]} AND "communityId" = ${communityId} FOR UPDATE`,
    );
    await gate.locked;

    const add = start(
      as('owner').post('/api/channel-membership', {
        userId: id[victim],
        channelId: channel.id,
      }),
    );
    await waitBlocked(1);
    const deletion = start(as('owner').del(`/api/users/admin/${id[victim]}`));
    await waitBlocked(2);
    await gate.release();

    const [added, deleted] = [await add, await deletion];
    expect(deleted.status).toBeLessThan(300);
    expect(added.status).toBeLessThan(500);
    expect([201, 403, 404]).toContain(added.status);
    expect(await db.user.count({ where: { id: id[victim] } })).toBe(0);
    expect(
      await db.channelMembership.count({ where: { userId: id[victim] } }),
    ).toBe(0);
  });

  describe('a role is only given to a member', () => {
    const rolesOf = (who: string, target: string) =>
      db.userRoles.count({
        where: { userId: id[who], communityId: target },
      });
    const membershipsOf = (who: string, target: string) =>
      db.membership.count({
        where: { userId: id[who], communityId: target },
      });
    const roleNamed = (target: string, name: string) =>
      db.role.findFirstOrThrow({ where: { communityId: target, name } });
    const holdRole = (roleId: string) =>
      hold(
        (tx) =>
          tx.$queryRaw`SELECT 1 FROM "Role" WHERE "id" = ${roleId} FOR UPDATE`,
      );
    /** Until the request has answered, or `n` backends wait for a lock. */
    const answeredOrBlocked = (req: Promise<unknown>, n: number) =>
      Promise.race([req, waitBlocked(n).catch(() => undefined)]);
    const readGeneral = async (who: string, target: string) =>
      as(who).get(`/api/messages/channel/${(await generalOf(target)).id}`);

    it('when joining overlaps leaving', async () => {
      const target = await newCommunity('Join and leave');
      const code = await inviteTo(target);
      const who = await newUser('joiner');
      const gate = holdRole((await roleNamed(target, 'Member')).id);
      await gate.locked;

      const join = start(as(who).post(`/api/invite/${code}/accept`));
      await waitBlocked(1);
      const leave = start(as(who).del(`/api/membership/leave/${target}`));
      await answeredOrBlocked(leave, 2);
      await gate.release();
      await join;
      await leave;

      expect(await rolesOf(who, target)).toBe(await membershipsOf(who, target));
      if (await membershipsOf(who, target)) {
        await as(who).del(`/api/membership/leave/${target}`).expect(204);
      }
      expect(await rolesOf(who, target)).toBe(0);
      expect((await readGeneral(who, target)).status).toBe(403);
    });

    it('when assigning a role overlaps a removal', async () => {
      const target = await newCommunity('Assign and remove');
      const who = await newUser('promoted');
      await as('owner')
        .post('/api/membership', { userId: id[who], communityId: target })
        .expect(201);
      const role = await roleNamed(target, 'Moderator');
      const gate = holdRole(role.id);
      await gate.locked;

      const assign = start(
        as('owner').post(`/api/roles/community/${target}/assign`, {
          userId: id[who],
          roleId: role.id,
        }),
      );
      await waitBlocked(1);
      const removal = start(
        as('owner').del(`/api/membership/community/${target}/user/${id[who]}`),
      );
      await answeredOrBlocked(removal, 2);
      await gate.release();
      await assign;
      expect((await removal).status).toBe(204);

      expect(await membershipsOf(who, target)).toBe(0);
      expect(await rolesOf(who, target)).toBe(0);
    });

    it('and a role row without a membership opens no channel', async () => {
      const target = await newCommunity('Row without membership');
      const who = await newUser('outsider');
      await db.userRoles.create({
        data: {
          userId: id[who],
          communityId: target,
          roleId: (await roleNamed(target, 'Member')).id,
        },
      });

      expect((await readGeneral(who, target)).status).toBe(403);
    });

    it('and the migration deletes only the community roles of non-members', async () => {
      const target = await newCommunity('Migration');
      const other = await newCommunity('Migration other');
      const member = await newUser('stays');
      const gone = await newUser('gone');
      const memberRole = await roleNamed(target, 'Member');
      const instanceRole = await db.role.create({
        data: { name: `sam-instance-${++counter}`, actions: [] },
      });
      await db.membership.create({
        data: { userId: id[member], communityId: target },
      });
      // Membership of another community doesn't count
      await db.membership.create({
        data: { userId: id[gone], communityId: other },
      });
      await db.userRoles.createMany({
        data: [
          { userId: id[member], communityId: target, roleId: memberRole.id },
          { userId: id[gone], communityId: target, roleId: memberRole.id },
          {
            userId: id[gone],
            communityId: other,
            roleId: (await roleNamed(other, 'Member')).id,
          },
          { userId: id[gone], roleId: instanceRole.id, isInstanceRole: true },
        ],
      });
      const before = await db.userRoles.findMany({ select: { id: true } });
      const stray = await db.userRoles.findFirstOrThrow({
        where: { userId: id[gone], communityId: target },
      });

      await db.$executeRawUnsafe(
        fs.readFileSync(
          path.join(
            __dirname,
            '../prisma/migrations/20261221120000_remove_roles_without_membership/migration.sql',
          ),
          'utf8',
        ),
      );

      const after = await db.userRoles.findMany({ select: { id: true } });
      const ids = after.map((r) => r.id);
      expect(ids).not.toContain(stray.id);
      expect(await rolesOf(member, target)).toBe(1);
      expect(await rolesOf(gone, other)).toBe(1);
      expect(
        await db.userRoles.count({
          where: { userId: id[gone], isInstanceRole: true },
        }),
      ).toBe(1);
      // The row added without membership in the test above goes too
      expect(before.length - after.length).toBeGreaterThanOrEqual(1);
      expect(
        await db.$queryRaw`SELECT 1 FROM "UserRoles" ur WHERE ur."communityId" IS NOT NULL AND NOT EXISTS (SELECT 1 FROM "Membership" m WHERE m."userId" = ur."userId" AND m."communityId" = ur."communityId")`,
      ).toEqual([]);
    });
  });

  describe('banning', () => {
    const ban = (by: string, target: string, userId: string) =>
      start(as(by).post(`/api/moderation/ban/${target}/${userId}`));
    const membershipsOf = (who: string, target: string) =>
      db.membership.count({
        where: { userId: id[who], communityId: target },
      });

    /** A community, an invite to it and a user who is in it. */
    async function joined(name: string) {
      const target = await newCommunity(name);
      const code = await inviteTo(target);
      const who = await newUser('banned');
      await as(who).post(`/api/invite/${code}/accept`).expect(200);
      return { target, code, who };
    }

    it('works on someone who already left, who then cannot come back', async () => {
      const { target, code, who } = await joined('Ban after leaving');
      await as(who).del(`/api/membership/leave/${target}`).expect(204);

      expect((await ban('owner', target, id[who])).status).toBe(200);
      await as(who).post(`/api/invite/${code}/accept`);

      expect(await membershipsOf(who, target)).toBe(0);
    });

    it('answers 404 for a user who does not exist', async () => {
      const target = await newCommunity('Ban nobody');
      expect(
        (await ban('owner', target, '00000000-0000-4000-8000-000000000000'))
          .status,
      ).toBe(404);
    });

    it('never applies to the instance owner, member or not', async () => {
      const target = await newCommunity('Ban the owner');
      const admin = await newUser('admin');
      await as('owner')
        .post('/api/membership', { userId: id[admin], communityId: target })
        .expect(201);
      const role = await db.role.findFirstOrThrow({
        where: { communityId: target, name: 'Community Admin' },
      });
      await as('owner')
        .post(`/api/roles/community/${target}/assign`, {
          userId: id[admin],
          roleId: role.id,
        })
        .expect(204);
      await as('owner').del(`/api/membership/leave/${target}`).expect(204);

      expect((await ban(admin, target, id.owner)).status).toBe(403);
    });

    it('overlapping a join that started first removes the new membership', async () => {
      const { target, code, who } = await joined('Join then ban');
      await as(who).del(`/api/membership/leave/${target}`).expect(204);
      const member = await db.role.findFirstOrThrow({
        where: { communityId: target, name: 'Member' },
      });
      const gate = hold(
        (tx) =>
          tx.$queryRaw`SELECT 1 FROM "Role" WHERE "id" = ${member.id} FOR UPDATE`,
      );
      await gate.locked;

      const join = start(as(who).post(`/api/invite/${code}/accept`));
      await waitBlocked(1);
      const banned = ban('owner', target, id[who]);
      await Promise.race([banned, waitBlocked(2).catch(() => undefined)]);
      await gate.release();
      await join;

      expect((await banned).status).toBe(200);
      expect(await membershipsOf(who, target)).toBe(0);
      expect(
        await db.userRoles.count({
          where: { userId: id[who], communityId: target },
        }),
      ).toBe(0);
    });

    it('overlapping a join that started second keeps the user out', async () => {
      const { target, code, who } = await joined('Ban then join');
      await as(who).del(`/api/membership/leave/${target}`).expect(204);
      // The ban row needs the community row (foreign key)
      const gate = hold(
        (tx) =>
          tx.$queryRaw`SELECT 1 FROM "Community" WHERE "id" = ${target} FOR UPDATE`,
      );
      await gate.locked;

      const banned = ban('owner', target, id[who]);
      await waitBlocked(1);
      const join = start(as(who).post(`/api/invite/${code}/accept`));
      await Promise.race([join, waitBlocked(2).catch(() => undefined)]);
      await gate.release();
      await join;

      expect((await banned).status).toBe(200);
      expect(await membershipsOf(who, target)).toBe(0);
    });
  });

  describe('an ended timeout', () => {
    /** A timeout row that ended a minute ago. */
    async function ended(name: string) {
      const target = await newCommunity(name);
      const row = await db.communityTimeout.create({
        data: {
          communityId: target,
          userId: id.owner,
          moderatorId: id.owner,
          expiresAt: new Date(Date.now() - 60_000),
        },
      });
      return { target, row };
    }
    const holdRow = (rowId: string) =>
      hold(
        (tx) =>
          tx.$queryRaw`SELECT 1 FROM "CommunityTimeout" WHERE "id" = ${rowId} FOR UPDATE`,
      );

    it('is cleaned up once by requests that arrive together', async () => {
      const { target, row } = await ended('Two readers');
      const moderation = app.get(ModerationService);
      const gate = holdRow(row.id);
      await gate.locked;

      const calls = Promise.allSettled([
        moderation.isUserTimedOut(target, id.owner),
        moderation.isUserTimedOut(target, id.owner),
        moderation.getTimeoutList(target),
      ]);
      await waitBlocked(3);
      await gate.release();

      expect(await calls).toEqual([
        { status: 'fulfilled', value: { isTimedOut: false } },
        { status: 'fulfilled', value: { isTimedOut: false } },
        { status: 'fulfilled', value: [] },
      ]);
    });

    it('that is renewed after it was read is kept', async () => {
      const { target, row } = await ended('Renewed');
      const moderation = app.get(ModerationService);
      const gate = holdRow(row.id);
      await gate.locked;

      const checked = moderation.isUserTimedOut(target, id.owner);
      const listed = moderation.getTimeoutList(target);
      await waitBlocked(2);
      await gate.release((tx) =>
        tx.communityTimeout.update({
          where: { id: row.id },
          data: { expiresAt: new Date(Date.now() + 600_000) },
        }),
      );
      await Promise.all([checked, listed]);

      expect(await db.communityTimeout.count({ where: { id: row.id } })).toBe(
        1,
      );
    });
  });

  describe('overlapping removals, bans and community deletion', () => {
    /** A community, and a user who joined it through an invite. */
    async function joined(name: string) {
      const target = await newCommunity(name);
      const who = await newUser('member');
      await as(who)
        .post(`/api/invite/${await inviteTo(target)}/accept`)
        .expect(200);
      return { target, who };
    }
    const accept = async (who: string, target: string) =>
      start(as(who).post(`/api/invite/${await inviteTo(target)}/accept`));
    const banOf = (who: string, target: string) =>
      db.communityBan.findFirst({
        where: { userId: id[who], communityId: target },
      });
    const rowsOf = async (who: string, target: string) => ({
      memberships: await db.membership.count({
        where: { userId: id[who], communityId: target },
      }),
      roles: await db.userRoles.count({
        where: { userId: id[who], communityId: target },
      }),
    });
    /** The `userBanned` events sent to `who`'s own room while `run` ran. */
    const banEventsTo = async (who: string, run: () => Promise<unknown>) => {
      const spy = jest.spyOn(app.get(WebsocketService), 'sendToRoom');
      try {
        await run();
        return spy.mock.calls.filter(
          (call) =>
            String(call[1]) === String(ServerEvents.USER_BANNED) &&
            String(call[0]) === RoomName.user(id[who]),
        );
      } finally {
        spy.mockRestore();
      }
    };

    it.each(['leaving', 'a kick'])(
      'a ban overlapping %s still stands',
      async (how) => {
        const { target, who } = await joined(`Ban and ${how}`);
        const role = await db.userRoles.findFirstOrThrow({
          where: { userId: id[who], communityId: target },
        });
        // The removal takes the membership lock, then parks on its role row
        const gate = hold(
          (tx) =>
            tx.$queryRaw`SELECT 1 FROM "UserRoles" WHERE "id" = ${role.id} FOR UPDATE`,
        );
        await gate.locked;

        const events = await banEventsTo(who, async () => {
          const removal = start(
            how === 'leaving'
              ? as(who).del(`/api/membership/leave/${target}`)
              : as('owner').post(`/api/moderation/kick/${target}/${id[who]}`),
          );
          await waitBlocked(1);
          const ban = start(
            as('owner').post(`/api/moderation/ban/${target}/${id[who]}`),
          );
          await waitBlocked(2);
          await gate.release();
          expect((await removal).status).toBeLessThan(300);
          expect((await ban).status).toBe(200);
        });

        // The removal got there first, so the ban removed nobody
        expect(events).toEqual([]);
        expect((await banOf(who, target))?.active).toBe(true);
        await accept(who, target);
        expect(await rowsOf(who, target)).toEqual({
          memberships: 0,
          roles: 0,
        });
      },
    );

    it('a community admin banning a non-member sends that user nothing', async () => {
      const admin = await newAdmin();
      const stranger = await newUser('stranger');

      const events = await banEventsTo(stranger, () =>
        as(admin)
          .post(`/api/moderation/ban/${communityId}/${id[stranger]}`, {
            reason: 'any text',
          })
          .expect(200),
      );

      expect(events).toEqual([]);
      expect((await banOf(stranger, communityId))?.active).toBe(true);
    });

    it('a temporary ban that ran out can be replaced', async () => {
      const { target, who } = await joined('Ban again');
      const url = `/api/moderation/ban/${target}/${id[who]}`;
      await as('owner').post(url).expect(200);
      await db.communityBan.updateMany({
        where: { communityId: target },
        data: { expiresAt: new Date(Date.now() - 60_000) },
      });

      await as('owner').post(url).expect(200);
      await accept(who, target);

      expect(await banOf(who, target)).toMatchObject({
        active: true,
        expiresAt: null,
      });
      expect((await rowsOf(who, target)).memberships).toBe(0);
    });

    it('expiring a ban does not clear one renewed meanwhile', async () => {
      const { target, who } = await joined('Renewed ban');
      await as('owner')
        .post(`/api/moderation/ban/${target}/${id[who]}`)
        .expect(200);
      await db.communityBan.updateMany({
        where: { communityId: target },
        data: { expiresAt: new Date(Date.now() - 60_000) },
      });
      const ban = await banOf(who, target);
      // The join reads the expired ban, then waits to deactivate it
      const gate = hold(
        (tx) =>
          tx.$queryRaw`SELECT 1 FROM "CommunityBan" WHERE "id" = ${ban!.id} FOR UPDATE`,
      );
      await gate.locked;

      const join = accept(who, target);
      await waitBlocked(1);
      await gate.release((tx) =>
        tx.communityBan.update({
          where: { id: ban!.id },
          data: { expiresAt: null },
        }),
      );
      await join;

      expect((await banOf(who, target))?.active).toBe(true);
      expect((await rowsOf(who, target)).memberships).toBe(0);
    });

    it('a role row left over does not block joining', async () => {
      const target = await newCommunity('Leftover role');
      const who = await newUser('returning');
      const role = await db.role.findFirstOrThrow({
        where: { communityId: target, name: 'Member' },
      });
      await db.userRoles.create({
        data: { userId: id[who], communityId: target, roleId: role.id },
      });

      const join = await accept(who, target);

      expect(join.body).toMatchObject({ joined: [{ id: target }] });
      expect(await rowsOf(who, target)).toEqual({ memberships: 1, roles: 1 });
    });

    /**
     * The deletion parks on `park`'s row, holding what it locked so far; then
     * `other` starts.
     */
    async function duringDeletion(
      target: string,
      park: (tx: Prisma.TransactionClient) => Promise<unknown>,
      other: () => request.Test,
    ) {
      const gate = hold(park);
      await gate.locked;
      const deletion = start(as('owner').del(`/api/community/${target}`));
      await waitBlocked(1);
      const overlapping = start(other());
      await waitBlocked(2);
      await gate.release();
      const [deleted, result] = [await deletion, await overlapping];
      expect(deleted.status).toBeLessThan(300);
      expect(result.status).toBeGreaterThanOrEqual(400);
      expect(result.status).toBeLessThan(500);
      expect(await db.community.count({ where: { id: target } })).toBe(0);
    }

    it('joining overlapping a community deletion answers cleanly', async () => {
      const target = await newCommunity('Delete and join');
      const code = await inviteTo(target);
      const who = await newUser('late');

      await duringDeletion(
        target,
        (tx) =>
          tx.$queryRaw`SELECT 1 FROM "Membership" WHERE "communityId" = ${target} FOR UPDATE`,
        () => as(who).post(`/api/invite/${code}/accept`),
      );
    });

    it('assigning a role overlapping a community deletion answers cleanly', async () => {
      const { target, who } = await joined('Delete and assign');
      const role = await db.role.findFirstOrThrow({
        where: { communityId: target, name: 'Moderator' },
      });

      await duringDeletion(
        target,
        (tx) =>
          tx.$queryRaw`SELECT 1 FROM "UserRoles" WHERE "communityId" = ${target} AND "userId" = ${id.owner} FOR UPDATE`,
        () =>
          as('owner').post(`/api/roles/community/${target}/assign`, {
            userId: id[who],
            roleId: role.id,
          }),
      );
    });

    it.each(['ban', 'kick'])(
      'a %s overlapping a community deletion answers cleanly',
      async (action) => {
        const { target, who } = await joined(`Delete and ${action}`);
        const log = await db.moderationLog.create({
          data: {
            communityId: target,
            moderatorId: id.owner,
            action: 'UNBAN_USER',
          },
        });

        await duringDeletion(
          target,
          (tx) =>
            tx.$queryRaw`SELECT 1 FROM "ModerationLog" WHERE "id" = ${log.id} FOR UPDATE`,
          () =>
            as('owner').post(`/api/moderation/${action}/${target}/${id[who]}`),
        );
      },
    );
  });
});
