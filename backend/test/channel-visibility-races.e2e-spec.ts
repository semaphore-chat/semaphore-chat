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
import { lockHarness } from './helpers/lock-harness';

/**
 * Who ends up on a private channel's member list when requests overlap,
 * against real Postgres.
 *
 * Every race is made deterministic the same way: the test holds a row lock in
 * a transaction of its own, starts the requests, waits until pg_stat_activity
 * shows them blocked (a bounded poll), then releases the lock. The requests
 * then run in a known order.
 */
describe('Channel visibility races (e2e)', () => {
  let app: E2eApp;
  let db: DatabaseService;
  let communityId: string;
  const password = 'Password123!';
  const token: Record<string, string> = {};
  const id: Record<string, string> = {};
  let counter = 0;

  const as = (who: string) => ({
    post: (url: string, body: object = {}) =>
      request(app.getHttpServer())
        .post(url)
        .set('Authorization', `Bearer ${token[who]}`)
        .send(body),
    patch: (url: string, body: object) =>
      request(app.getHttpServer())
        .patch(url)
        .set('Authorization', `Bearer ${token[who]}`)
        .send(body),
    del: (url: string) =>
      request(app.getHttpServer())
        .delete(url)
        .set('Authorization', `Bearer ${token[who]}`),
  });

  /** Send a request now, without waiting for the answer. */
  const start = (req: request.Test) =>
    req.then((res) => ({ status: res.status, body: res.body as unknown }));

  async function newUser(name: string, code?: string) {
    const username = `crv-${name}-${++counter}`;
    const user = await registerUser(app, { username, password }, code);
    token[username] = (await loginUser(app, username, password)).accessToken;
    id[username] = user.id;
    return username;
  }

  /** A member of the community holding the Community Admin role. */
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

  async function newChannel(isPrivate: boolean) {
    const res = await as('owner')
      .post('/api/channels', {
        name: `crv-channel-${++counter}`,
        communityId,
        type: 'TEXT',
        isPrivate,
      })
      .expect(201);
    return (res.body as { id: string }).id;
  }

  const { hold, waitBlocked } = lockHarness(() => db);

  const lockChannelRow =
    (channelId: string) => (tx: Prisma.TransactionClient) =>
      tx.$queryRaw`SELECT 1 FROM "Channel" WHERE "id" = ${channelId} FOR UPDATE`;

  const rows = (channelId: string, who: string) =>
    db.channelMembership.count({ where: { channelId, userId: id[who] } });

  beforeAll(async () => {
    app = await createE2eApp();
    db = app.get(DatabaseService);
    await resetDatabase(app);
    await seedInstanceInvite(app);
    await newUser('owner'); // the first user is the instance owner
    token.owner = token[Object.keys(token)[0]];
    id.owner = id[Object.keys(id)[0]];
    const community = await as('owner')
      .post('/api/community', { name: 'Races', description: 'e2e' })
      .expect(201);
    communityId = (community.body as { id: string }).id;
  });

  afterAll(async () => {
    await app.close();
  });

  it('a rename that overlaps someone else making the channel private does not put the renamer on the list', async () => {
    const admin = await newAdmin();
    const channelId = await newChannel(false);
    const flip = hold(lockChannelRow(channelId));
    await flip.locked;

    const rename = start(
      as(admin).patch(`/api/channels/${channelId}`, { name: 'renamed-race' }),
    );
    await waitBlocked(1);
    await flip.release((tx) =>
      tx.channel.update({
        where: { id: channelId },
        data: { isPrivate: true },
      }),
    );

    expect((await rename).status).toBe(200);
    expect(await rows(channelId, admin)).toBe(0);
  });

  it('two people flipping at once: the later request, now outdated, is refused and the channel stays private', async () => {
    const admin = await newAdmin();
    const channelId = await newChannel(false);
    const gate = hold(lockChannelRow(channelId));
    await gate.locked;

    const hide = start(
      as(admin).patch(`/api/channels/${channelId}`, { isPrivate: true }),
    );
    await waitBlocked(1);
    const show = start(
      as('owner').patch(`/api/channels/${channelId}`, { isPrivate: false }),
    );
    await waitBlocked(2);
    await gate.release();

    expect((await hide).status).toBe(200);
    expect((await show).status).toBe(409);
    const channel = await db.channel.findUniqueOrThrow({
      where: { id: channelId },
    });
    expect(channel.isPrivate).toBe(true);
    expect(await rows(channelId, admin)).toBe(1);
  });

  it('two requests for the same flip: only the one that made the change adds its row', async () => {
    const admin = await newAdmin();
    const other = await newAdmin();
    const channelId = await newChannel(false);
    const gate = hold(lockChannelRow(channelId));
    await gate.locked;

    const first = start(
      as(admin).patch(`/api/channels/${channelId}`, { isPrivate: true }),
    );
    await waitBlocked(1);
    const second = start(
      as(other).patch(`/api/channels/${channelId}`, { isPrivate: true }),
    );
    await waitBlocked(2);
    await gate.release();

    expect((await first).status).toBe(200);
    expect((await second).status).toBe(200);
    expect(await rows(channelId, admin)).toBe(1);
    expect(await rows(channelId, other)).toBe(0);
  });

  it('a flip that overlaps the removal of its actor leaves no row behind', async () => {
    const admin = await newAdmin();
    const channelId = await newChannel(false);
    // The flip share-locks the actor's roles after their membership: holding
    // them exclusively parks the flip with the membership locked
    const gate = hold(
      (tx) =>
        tx.$queryRaw`SELECT 1 FROM "UserRoles" WHERE "userId" = ${id[admin]} FOR UPDATE`,
    );
    await gate.locked;

    const flip = start(
      as(admin).patch(`/api/channels/${channelId}`, { isPrivate: true }),
    );
    await waitBlocked(1);
    const removal = start(
      as('owner').del(
        `/api/membership/community/${communityId}/user/${id[admin]}`,
      ),
    );
    // Either the removal waits for the flip's lock, or it ran to the end
    await Promise.race([removal, waitBlocked(2)]);
    await gate.release();

    expect((await flip).status).toBe(200);
    expect((await removal).status).toBe(204);
    expect(await rows(channelId, admin)).toBe(0);
    expect(
      await db.membership.count({ where: { userId: id[admin], communityId } }),
    ).toBe(0);
  });

  it('adding someone to a channel that becomes public meanwhile adds no row', async () => {
    const admin = await newAdmin();
    const channelId = await newChannel(true);
    const gate = hold(lockChannelRow(channelId));
    await gate.locked;

    const add = start(
      as('owner').post('/api/channel-membership', {
        userId: id[admin],
        channelId,
      }),
    );
    await waitBlocked(1);
    await gate.release((tx) =>
      tx.channel.update({
        where: { id: channelId },
        data: { isPrivate: false },
      }),
    );

    expect((await add).status).toBe(403);
    expect(await rows(channelId, admin)).toBe(0);
  });

  /** A private channel with `who` on its list, so they may add to it. */
  async function channelManagedBy(who: string) {
    const channelId = await newChannel(true);
    await as('owner')
      .post('/api/channel-membership', { userId: id[who], channelId })
      .expect(201);
    return channelId;
  }

  async function newMember() {
    const who = await newUser('member');
    await as('owner')
      .post('/api/membership', { userId: id[who], communityId })
      .expect(201);
    return who;
  }

  it('adding someone while they leave: both finish', async () => {
    const admin = await newAdmin();
    const leaver = await newMember();
    const channelId = await channelManagedBy(admin);
    const gate = hold(
      (tx) =>
        tx.$queryRaw`SELECT 1 FROM "Membership" WHERE "userId" = ${id[leaver]} AND "communityId" = ${communityId} FOR SHARE`,
    );
    await gate.locked;

    const leaving = start(
      as(leaver).del(`/api/membership/leave/${communityId}`),
    );
    await waitBlocked(1);
    const adding = start(
      as(admin).post('/api/channel-membership', {
        userId: id[leaver],
        channelId,
      }),
    );
    await Promise.race([adding, waitBlocked(2)]);
    await gate.release();

    expect((await leaving).status).toBe(204);
    expect([201, 403]).toContain((await adding).status);
    expect(await rows(channelId, leaver)).toBe(0);
    expect(
      await db.membership.count({
        where: { userId: id[leaver], communityId },
      }),
    ).toBe(0);
  });

  it('taking a role from an admin while they add someone: both finish', async () => {
    const remover = await newAdmin();
    const adder = await newAdmin();
    const member = await newMember();
    const channelId = await channelManagedBy(adder);
    const extra = await db.role.create({
      data: { communityId, name: 'crv-extra', position: 500, actions: [] },
    });
    // The lowest id, so it is locked before the adder's admin role
    const assignment = await db.userRoles.create({
      data: {
        id: '00000000-0000-0000-0000-000000000000',
        userId: id[adder],
        communityId,
        roleId: extra.id,
        isInstanceRole: false,
      },
    });
    const gate = hold(
      (tx) =>
        tx.$queryRaw`SELECT 1 FROM "UserRoles" WHERE "id" = ${assignment.id} FOR SHARE`,
    );
    await gate.locked;

    const taking = start(
      as(remover).del(
        `/api/roles/community/${communityId}/users/${id[adder]}/roles/${extra.id}`,
      ),
    );
    await waitBlocked(1);
    const adding = start(
      as(adder).post('/api/channel-membership', {
        userId: id[member],
        channelId,
      }),
    );
    await waitBlocked(2);
    await gate.release();

    expect((await taking).status).toBe(204);
    expect((await adding).status).toBe(201);
  });

  it("adding someone does not wait for the adder's roles in another community", async () => {
    const admin = await newAdmin();
    const member = await newMember();
    const channelId = await channelManagedBy(admin);
    const other = await as('owner')
      .post('/api/community', { name: 'Races elsewhere', description: 'e2e' })
      .expect(201);
    const otherId = (other.body as { id: string }).id;
    await as('owner')
      .post('/api/membership', { userId: id[admin], communityId: otherId })
      .expect(201);
    // As a role removal in the other community holds them
    const gate = hold(
      (tx) =>
        tx.$queryRaw`SELECT 1 FROM "UserRoles" WHERE "userId" = ${id[admin]} AND "communityId" = ${otherId} FOR UPDATE`,
    );
    await gate.locked;

    const adding = start(
      as(admin).post('/api/channel-membership', {
        userId: id[member],
        channelId,
      }),
    );
    const first = await Promise.race([
      adding.then((res) => res.status),
      waitBlocked(1).then(() => 'blocked'),
    ]);
    await gate.release();
    await adding;

    expect(first).toBe(201);
  });

  describe('invite sign-ups and the general channel', () => {
    async function inviteTo(targetCommunityId: string) {
      const code = `crv-invite-${++counter}`;
      await db.instanceInvite.create({
        data: {
          code,
          defaultCommunities: { create: { communityId: targetCommunityId } },
        },
      });
      return code;
    }
    const generalOf = (targetCommunityId: string) =>
      db.channel.findFirstOrThrow({
        where: { communityId: targetCommunityId, name: 'general' },
      });

    it('a new user signing up through an invite is on the public general channel list', async () => {
      const code = await inviteTo(communityId);
      const who = await newUser('invitee', code);

      const general = await generalOf(communityId);
      expect(await rows(general.id, who)).toBe(1);
    });

    it('and is not when the general channel is private', async () => {
      const other = await as('owner')
        .post('/api/community', { name: 'Races private', description: 'e2e' })
        .expect(201);
      const otherId = (other.body as { id: string }).id;
      const general = await generalOf(otherId);
      await db.channel.update({
        where: { id: general.id },
        data: { isPrivate: true },
      });

      const who = await newUser('invitee', await inviteTo(otherId));

      expect(await rows(general.id, who)).toBe(0);
      expect(
        await db.membership.count({
          where: { userId: id[who], communityId: otherId },
        }),
      ).toBe(1);
    });
  });
});
