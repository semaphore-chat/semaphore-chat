import * as request from 'supertest';
import { Prisma } from '@prisma/client';
import { DatabaseService } from '@/database/database.service';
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
});
