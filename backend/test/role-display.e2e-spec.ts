import { readFileSync } from 'fs';
import { join } from 'path';
import { RbacActions } from '@prisma/client';
import { EventEmitter2 } from '@nestjs/event-emitter';
import { CommunityRolesService } from '@/roles/community-roles.service';
import { RoomName } from '@/common/utils/room-name.util';
import { RoomEvents } from '@/rooms/room-subscription.events';
import { WebsocketService } from '@/websocket/websocket.service';
import { authzFixture, AuthzFixture, unique } from './helpers/authz-fixture';
import { holdAfter } from './helpers/hold';
import { schemaErrors } from './helpers/wire-schema';

/**
 * A community role's colour and "show members separately": who may set them,
 * what is stored, and that every reply carrying a role matches openapi.json.
 *
 * owner    InstanceRole.OWNER, the first user registered
 * admin    Community Admin
 * mod      Moderator
 * member   Plain member
 */
describe('Role colour and grouping (e2e)', () => {
  const names = ['owner', 'admin', 'mod', 'member'] as const;
  type Who = (typeof names)[number];
  let f: AuthzFixture<Who>;

  interface Role {
    id: string;
    name: string;
    actions: RbacActions[];
    colour: string | null;
    hoist: boolean;
  }

  async function scene() {
    const c = await f.community();
    await f.join(c.id, 'admin', 'mod', 'member');
    await f.give(c.id, 'admin', c.adminRole);
    await f.give(c.id, 'mod', c.modRole);
    return c;
  }

  const create = (communityId: string, body: object, who: Who = 'admin') =>
    f
      .http()
      .post(`/api/roles/community/${communityId}`)
      .set('Authorization', f.bearer(who))
      .send({
        name: unique('role'),
        actions: [RbacActions.READ_COMMUNITY],
        ...body,
      });
  const update = (
    communityId: string,
    roleId: string,
    body: object,
    who: Who = 'admin',
  ) =>
    f
      .http()
      .put(`/api/roles/community/${communityId}/${roleId}`)
      .set('Authorization', f.bearer(who))
      .send(body);
  const stored = (id: string) => f.db.role.findUniqueOrThrow({ where: { id } });
  const get = (path: string, who: Who = 'owner') =>
    f.http().get(path).set('Authorization', f.bearer(who)).expect(200);

  beforeAll(async () => {
    f = await authzFixture('rd', names);
  });

  afterAll(async () => {
    await f.app.close();
  });

  it('a new community shows Admin and Moderator separately, uncoloured', async () => {
    const c = await scene();
    const rows = await f.db.role.findMany({ where: { communityId: c.id } });
    expect(
      Object.fromEntries(rows.map((r) => [r.name, [r.colour, r.hoist]])),
    ).toEqual({
      'Community Admin': [null, true],
      Moderator: [null, true],
      Member: [null, false],
    });
  });

  it('the migration groups existing community roles, not Member or instance roles', async () => {
    const c = await scene();
    const custom = await f.customRole(c.id, 30, []);
    const namedMember = await f.customRole(c.id, 40, [], 'Member');
    const instance = await f.instanceRole('Invite Manager');
    const statements = readFileSync(
      join(
        __dirname,
        '../prisma/migrations/20261222200000_add_role_colour_and_hoist/migration.sql',
      ),
      'utf8',
    )
      .replace(/^--.*$/gm, '')
      .split(';')
      .filter((s) => s.trim());

    const rollback = new Error('rollback');
    let grouped: Record<string, boolean> = {};
    await expect(
      f.db.$transaction(async (tx) => {
        // Back to the previous migration, for this transaction only
        await tx.$executeRawUnsafe(
          'ALTER TABLE "Role" DROP COLUMN "colour", DROP COLUMN "hoist"',
        );
        for (const statement of statements) {
          await tx.$executeRawUnsafe(statement);
        }
        const rows = await tx.role.findMany({
          select: { id: true, hoist: true },
        });
        grouped = Object.fromEntries(rows.map((r) => [r.id, r.hoist]));
        throw rollback;
      }),
    ).rejects.toBe(rollback);

    expect(
      [c.adminRole, c.modRole, custom, namedMember, c.memberRole, instance].map(
        (id) => grouped[id],
      ),
    ).toEqual([true, true, true, true, false, false]);
  });

  it('creates, edits and clears them; a missing field stays', async () => {
    const c = await scene();
    const plain = (await create(c.id, {}).expect(201)).body as Role;
    expect(plain).toMatchObject({ colour: null, hoist: false });

    const role = (
      await create(c.id, { colour: '#AABBCC', hoist: true }).expect(201)
    ).body as Role;
    expect(schemaErrors('RoleDto', role)).toEqual([]);
    expect(role).toMatchObject({ colour: '#aabbcc', hoist: true });

    const renamed = await update(c.id, role.id, {
      name: unique('renamed'),
    }).expect(200);
    expect(schemaErrors('RoleDto', renamed.body)).toEqual([]);
    expect(renamed.body).toMatchObject({ colour: '#aabbcc', hoist: true });

    const cleared = await update(c.id, role.id, {
      colour: null,
      hoist: false,
    }).expect(200);
    expect(cleared.body).toMatchObject({ colour: null, hoist: false });
    expect(await stored(role.id)).toMatchObject({ colour: null, hoist: false });
  });

  it.each([{ colour: '#FFF' }, { colour: 'red' }, { hoist: null }])(
    'refuses %p',
    async (body) => {
      const c = await scene();
      await create(c.id, body).expect(400);
      await update(c.id, c.modRole, body).expect(400);
    },
  );

  it('the Member role and instance roles have neither', async () => {
    const c = await scene();
    for (const body of [{ colour: '#112233' }, { hoist: true }]) {
      await update(c.id, c.memberRole, body, 'owner').expect(400);
      await f
        .http()
        .post('/api/roles/instance')
        .set('Authorization', f.bearer('owner'))
        .send({
          name: unique('instance'),
          actions: [RbacActions.READ_USER],
          ...body,
        })
        .expect(400);
      await f
        .http()
        .put(`/api/roles/instance/${await f.instanceRole('Invite Manager')}`)
        .set('Authorization', f.bearer('owner'))
        .send(body)
        .expect(400);
    }
    expect(await stored(c.memberRole)).toMatchObject({
      colour: null,
      hoist: false,
    });
  });

  it('follows the rank rule', async () => {
    const c = await scene();
    const helper = await f.customRole(c.id, 30, [RbacActions.UPDATE_ROLE]);
    await f.give(c.id, 'member', helper);
    await update(c.id, c.modRole, { colour: '#112233' }, 'member').expect(403);
    await update(c.id, c.modRole, { hoist: false }, 'member').expect(403);
    await update(c.id, c.modRole, { colour: '#112233' }, 'mod').expect(403);
    await update(c.id, c.modRole, { colour: '#112233' }).expect(200);
  });

  it('an edit from a stale editor keeps or refuses what changed meanwhile', async () => {
    const c = await scene();
    const id = c.modRole;
    await update(c.id, id, { colour: '#111111' }).expect(200);

    // Unchanged by this editor: what is stored stays
    await update(c.id, id, {
      colour: '#000000',
      baseColour: '#000000',
      hoist: true,
      baseHoist: true,
    }).expect(200);
    expect(await stored(id)).toMatchObject({ colour: '#111111', hoist: true });

    // Changed by both: refused, nothing written
    await update(c.id, id, {
      colour: '#222222',
      baseColour: null,
      hoist: false,
      baseHoist: true,
    }).expect(409);
    expect(await stored(id)).toMatchObject({ colour: '#111111', hoist: true });

    await update(c.id, id, {
      colour: '#222222',
      baseColour: '#111111',
    }).expect(200);
    expect(await stored(id)).toMatchObject({ colour: '#222222' });
  });

  it.each([
    ['refused', '#111111', 409],
    ['kept', undefined, 200],
  ])(
    'a colour saved while another is in flight is checked again (%s)',
    async (_name, winner, status) => {
      const c = await scene();
      const hold = holdAfter(
        f.app.get(CommunityRolesService),
        'standing',
        f.id.admin,
      );
      try {
        const first = update(c.id, c.modRole, {
          colour: '#222222',
          ...(winner && { baseColour: null }),
        }).then((res) => res);
        await hold.reached;
        await update(
          c.id,
          c.modRole,
          winner
            ? { colour: winner }
            : {
                actions: [RbacActions.READ_COMMUNITY],
              },
          'owner',
        ).expect(200);
        hold.release();
        expect((await first).status).toBe(status);
      } finally {
        hold.release();
        hold.restore();
      }
      const row = await stored(c.modRole);
      expect(row.colour).toBe(winner ?? '#222222');
      if (!winner) expect(row.actions).toEqual([RbacActions.READ_COMMUNITY]);
    },
  );

  it('reset keeps them and announces only what it changed', async () => {
    const c = await scene();
    await update(c.id, c.modRole, { colour: '#123456', hoist: false }).expect(
      200,
    );
    const custom = (await create(c.id, {}).expect(201)).body as Role;
    await f.db.role.delete({ where: { id: custom.id } });
    await update(c.id, c.memberRole, {
      actions: [RbacActions.READ_COMMUNITY],
    }).expect(200);
    const emit = jest.spyOn(f.app.get(EventEmitter2), 'emit');
    const send = jest.spyOn(f.app.get(WebsocketService), 'sendToRoom');
    const reset = await f
      .http()
      .post(`/api/roles/community/${c.id}/reset-defaults`)
      .set('Authorization', f.bearer('owner'))
      .expect(200);
    const events = emit.mock.calls.map(([event, payload]) => [
      event,
      (payload as { roleId: string }).roleId,
    ]);
    emit.mockRestore();
    const rooms = send.mock.calls
      .filter(([, event]) => String(event).startsWith('role'))
      .map(([room]) => room);
    send.mockRestore();
    expect(rooms.length).toBeGreaterThan(0);
    expect(new Set(rooms)).toEqual(new Set([RoomName.community(c.id)]));

    expect(schemaErrors('CommunityRolesResponseDto', reset.body)).toEqual([]);
    expect(await stored(c.modRole)).toMatchObject({
      colour: '#123456',
      hoist: false,
    });
    expect(events).toContainEqual([RoomEvents.ROLE_UPDATED, c.memberRole]);
    expect(events.map(([, roleId]) => roleId)).not.toContain(c.adminRole);
  });

  it('reset announces a default role it had to create again', async () => {
    const c = await scene();
    await f.db.role.delete({ where: { id: c.modRole } });
    const emit = jest.spyOn(f.app.get(EventEmitter2), 'emit');
    await f
      .http()
      .post(`/api/roles/community/${c.id}/reset-defaults`)
      .set('Authorization', f.bearer('owner'))
      .expect(200);
    const events = emit.mock.calls.map(([event, payload]) => [
      event,
      (payload as { roleId: string }).roleId,
    ]);
    emit.mockRestore();
    const made = await f.db.role.findFirstOrThrow({
      where: { communityId: c.id, name: 'Moderator' },
    });
    expect(made.hoist).toBe(true);
    expect(events).toContainEqual([RoomEvents.ROLE_CREATED, made.id]);
  });

  it('every reply that carries roles matches the spec', async () => {
    const c = await scene();
    await update(c.id, c.modRole, { colour: '#123456' }).expect(200);

    for (const path of [
      `/api/roles/my/community/${c.id}`,
      `/api/roles/my/channel/${c.generalChannel}`,
      `/api/roles/my/instance`,
      `/api/roles/user/${f.id.mod}/community/${c.id}`,
      `/api/roles/user/${f.id.mod}/channel/${c.generalChannel}`,
      `/api/roles/user/${f.id.mod}/instance`,
    ]) {
      const res = await get(path);
      expect([path, schemaErrors('UserRolesResponseDto', res.body)]).toEqual([
        path,
        [],
      ]);
    }
    const list = await get(`/api/roles/community/${c.id}`);
    expect(schemaErrors('CommunityRolesResponseDto', list.body)).toEqual([]);
    for (const path of [
      `/api/membership/community/${c.id}`,
      `/api/membership/channel/${c.generalChannel}/viewers`,
    ]) {
      const res = await get(path);
      expect([
        path,
        schemaErrors('PaginatedMembershipsResponseDto', res.body),
      ]).toEqual([path, []]);
    }
    const one = await get(`/api/membership/community/${c.id}/user/${f.id.mod}`);
    expect(schemaErrors('MembershipResponseDto', one.body)).toEqual([]);

    const roleIds = (list.body as { roles: Role[] }).roles.map((r) => r.id);
    const reordered = await f
      .http()
      .patch(`/api/roles/community/${c.id}/reorder`)
      .set('Authorization', f.bearer('owner'))
      .send({ roleIds })
      .expect(200);
    const instanceRoles = await get('/api/roles/instance/all');
    const made = await f
      .http()
      .post('/api/roles/instance')
      .set('Authorization', f.bearer('owner'))
      .send({ name: unique('instance'), actions: [RbacActions.READ_USER] })
      .expect(201);
    const edited = await f
      .http()
      .put(`/api/roles/instance/${(made.body as Role).id}`)
      .set('Authorization', f.bearer('owner'))
      .send({ actions: [RbacActions.UPDATE_USER] })
      .expect(200);
    for (const role of [
      ...(reordered.body as Role[]),
      ...(instanceRoles.body as Role[]),
      made.body as Role,
      edited.body as Role,
    ]) {
      expect(schemaErrors('RoleDto', role)).toEqual([]);
    }
  });
});
