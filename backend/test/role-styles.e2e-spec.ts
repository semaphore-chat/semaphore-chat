import { randomUUID } from 'crypto';
import { RbacActions } from '@prisma/client';
import { PresenceService } from '@/presence/presence.service';
import { expectNoSensitiveUserFields } from '@/test-utils';
import { authzFixture, AuthzFixture, unique } from './helpers/authz-fixture';
import { schemaErrors } from './helpers/wire-schema';

/**
 * GET /api/roles/community/:id/styles and
 * GET /api/membership/community/:id/online: what clients need to colour names
 * and group the member list in communities bigger than one member page. Both
 * are behind READ_MEMBER, like the member list.
 */
describe('Role styles and online members (e2e)', () => {
  const names = ['owner', 'member', 'mod', 'outsider'] as const;
  type Who = (typeof names)[number];
  let f: AuthzFixture<Who>;
  let presence: PresenceService;
  const connected: string[] = [];

  interface Styles {
    roles: {
      id: string;
      name: string;
      position: number;
      colour: string | null;
      hoist: boolean;
      userIds: string[];
    }[];
  }
  interface Online {
    members: {
      userId: string;
      idle: boolean;
      user: Record<string, unknown>;
    }[];
    total: number;
    truncated: boolean;
  }

  const connect = async (...ids: string[]) => {
    await Promise.all(
      ids.map((id) => presence.addConnection(id, `rs-${id}`, 600)),
    );
    connected.push(...ids);
  };

  async function scene() {
    const c = await f.community();
    await f.join(c.id, 'member', 'mod');
    await f.give(c.id, 'mod', c.modRole);
    return c;
  }

  const styles = (communityId: string, who: Who) =>
    f
      .http()
      .get(`/api/roles/community/${communityId}/styles`)
      .set('Authorization', f.bearer(who));
  const online = (communityId: string, who: Who) =>
    f
      .http()
      .get(`/api/membership/community/${communityId}/online`)
      .set('Authorization', f.bearer(who));

  beforeAll(async () => {
    f = await authzFixture('rs', names);
    presence = f.app.get(PresenceService);
  });

  afterEach(async () => {
    await Promise.all(
      connected
        .splice(0)
        .map((id) => presence.removeConnection(id, `rs-${id}`)),
    );
  });

  afterAll(async () => {
    await f.app.close();
  });

  it('refuses anyone who may not read the member list', async () => {
    const c = await scene();
    for (const get of [styles, online]) {
      await get(c.id, 'outsider').expect(403);
      await get(randomUUID(), 'member').expect(403);
    }
    await f.db.role.update({
      where: { id: c.memberRole },
      data: { actions: [RbacActions.READ_COMMUNITY] },
    });
    // Through the API, so cached permissions are dropped
    await f
      .http()
      .put(`/api/roles/community/${c.id}/${c.memberRole}`)
      .set('Authorization', f.bearer('owner'))
      .send({ actions: [RbacActions.READ_COMMUNITY] })
      .expect(200);
    for (const get of [styles, online]) {
      await get(c.id, 'member').expect(403);
    }
    await f.http().get(`/api/roles/community/${c.id}/styles`).expect(401);
    await f.http().get(`/api/membership/community/${c.id}/online`).expect(401);
  });

  it('lists every role but Member, with holders only where it shows', async () => {
    const c = await scene();
    const plain = await f.customRole(c.id, 30, [], unique('plain'));
    const coloured = await f.customRole(c.id, 30, [], unique('coloured'));
    await f.db.role.update({
      where: { id: coloured },
      data: { colour: '#112233' },
    });
    await f.give(c.id, 'member', plain);
    await f.give(c.id, 'member', coloured);

    const res = await styles(c.id, 'member').expect(200);
    expect(schemaErrors('CommunityRoleStylesDto', res.body)).toEqual([]);
    const { roles } = res.body as Styles;
    expect(roles.map((r) => r.id)).toEqual([
      c.adminRole,
      c.modRole,
      // Equal positions: lower id first
      ...[plain, coloured].sort(),
    ]);
    const by = Object.fromEntries(roles.map((r) => [r.id, r]));
    expect(by[c.modRole]).toMatchObject({
      hoist: true,
      colour: null,
      userIds: [f.id.mod],
    });
    expect(by[plain].userIds).toEqual([]);
    expect(by[coloured]).toMatchObject({
      colour: '#112233',
      hoist: false,
      userIds: [f.id.member],
    });
  });

  it('lists who is online, grouped first, with public fields only', async () => {
    const c = await scene();
    expect((await online(c.id, 'member').expect(200)).body).toEqual({
      members: [],
      total: 0,
      truncated: false,
    });

    await f.db.user.update({
      where: { id: f.id.member },
      data: { displayName: 'aaa first by name' },
    });
    await connect(f.id.member, f.id.mod, f.id.outsider);
    const res = await online(c.id, 'member').expect(200);
    expect(schemaErrors('OnlineMembersDto', res.body)).toEqual([]);
    const body = res.body as Online;
    expect(body.members.map((m) => [m.userId, m.idle])).toEqual([
      [f.id.mod, false],
      [f.id.member, false],
    ]);
    expect(body).toMatchObject({ total: 2, truncated: false });
    body.members.forEach((m) => expectNoSensitiveUserFields(m.user));
  });

  it('flags idle members', async () => {
    const c = await scene();
    await connect(f.id.member);
    const connection = `rs-${f.id.member}`;
    const grace = process.env.PRESENCE_IDLE_GRACE_MS;
    process.env.PRESENCE_IDLE_GRACE_MS = '0';
    try {
      await presence.touchSeen(f.id.member, connection);
      await presence.setConnectionIdle(f.id.member, connection, true);
      await presence.updateStatus(f.id.member);
      const res = await online(c.id, 'member').expect(200);
      expect((res.body as Online).members).toMatchObject([
        { userId: f.id.member, idle: true },
      ]);
    } finally {
      if (grace === undefined) delete process.env.PRESENCE_IDLE_GRACE_MS;
      else process.env.PRESENCE_IDLE_GRACE_MS = grace;
    }
  });

  it('keeps 1000, with a grouped member who joined last among them', async () => {
    const c = await scene();
    const crowd = Array.from({ length: 1200 }, () => randomUUID());
    await f.db.user.createMany({
      data: crowd.map((id, i) => ({
        id,
        username: `crowd-${String(i).padStart(4, '0')}`,
        hashedPassword: 'x',
      })),
    });
    await f.db.membership.createMany({
      data: crowd.map((userId) => ({ userId, communityId: c.id })),
    });
    // Last by join date and by name
    const last = crowd[1199];
    await f.db.userRoles.create({
      data: { userId: last, communityId: c.id, roleId: c.modRole },
    });
    await connect(...crowd);

    const res = await online(c.id, 'member').expect(200);
    expect(schemaErrors('OnlineMembersDto', res.body)).toEqual([]);
    const body = res.body as Online;
    expect(body.members).toHaveLength(1000);
    expect(body).toMatchObject({ total: 1200, truncated: true });
    expect(body.members[0].userId).toBe(last);
    expect(body.members[1].userId).toBe(crowd[0]);
  }, 120_000);
});
