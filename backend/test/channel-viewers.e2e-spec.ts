import { OverwriteTarget, RbacActions } from '@prisma/client';
import { RbacResourceType } from '@/auth/rbac-resource.decorator';
import { ChannelAccessService } from '@/roles/channel-access.service';
import { PermissionsService } from '@/roles/permissions.service';
import { SENSITIVE_USER_FIELDS } from '@/test-utils/helpers/user-dto.helper';
import { authzFixture, AuthzFixture, unique } from './helpers/authz-fixture';

/**
 * Who can see a channel (#1349), against real Postgres.
 *
 * GET /membership/channel/:id/viewers, and above all the agreement between
 * the viewer query (viewerWhere) and the per-user permission check over every
 * mix of privacy, member list and READ_CHANNEL overwrites, including rows the
 * API never writes (EVERYONE, MEMBER), so they are written directly.
 *
 * owner     instance owner, in the community
 * boss      community owner (Community Admin)
 * plain     default Member role only
 * a, b, ab  Member plus role A, role B, both
 * listed    Member, on the private channels' member lists
 * bare      a member with no role at all
 * outsider  not in the community (but with stray rows: role, list, override)
 */
const WHO = [
  'owner',
  'boss',
  'plain',
  'a',
  'b',
  'ab',
  'listed',
  'bare',
  'outsider',
] as const;
type Who = (typeof WHO)[number];

interface Page {
  members: {
    userId: string;
    user: Record<string, unknown>;
    roles?: { id: string }[];
  }[];
  continuationToken?: string;
}

describe('Channel viewers (e2e)', () => {
  let f: AuthzFixture<Who>;
  let communityId: string;
  let roleA: string;
  let roleB: string;
  let access: ChannelAccessService;
  let permissions: PermissionsService;

  const channel = async (isPrivate: boolean, listed: Who[] = []) => {
    const { id } = await f.db.channel.create({
      data: { name: unique('ch'), communityId, type: 'TEXT', isPrivate },
    });
    for (const who of listed) {
      await f.db.channelMembership.create({
        data: { channelId: id, userId: f.id[who] },
      });
    }
    return id;
  };

  const viewers = (who: Who, channelId: string, query = '') =>
    f
      .http()
      .get(`/api/membership/channel/${channelId}/viewers${query}`)
      .set('Authorization', f.bearer(who));

  const allPages = async (who: Who, channelId: string, limit: number) => {
    const ids: string[] = [];
    let token: string | undefined;
    do {
      const res = await viewers(
        who,
        channelId,
        `?limit=${limit}${token ? `&continuationToken=${token}` : ''}`,
      ).expect(200);
      const page = res.body as Page;
      ids.push(...page.members.map((m) => m.userId));
      token = page.continuationToken;
    } while (token);
    return ids;
  };

  const ids = (...who: Who[]) => who.map((w) => f.id[w]).sort();

  beforeAll(async () => {
    f = await authzFixture('viewers', WHO);
    access = f.app.get(ChannelAccessService);
    permissions = f.app.get(PermissionsService);
    const community = await f.community();
    communityId = community.id;
    await f.join(
      communityId,
      'boss',
      'plain',
      'a',
      'b',
      'ab',
      'listed',
      'bare',
    );
    await f.give(communityId, 'boss', community.adminRole);
    roleA = await f.customRole(communityId, 500, [], 'role-a');
    roleB = await f.customRole(communityId, 501, [], 'role-b');
    await f.give(communityId, 'a', roleA);
    await f.give(communityId, 'b', roleB);
    await f.give(communityId, 'ab', roleA);
    await f.give(communityId, 'ab', roleB);
    await f.db.userRoles.deleteMany({
      where: { communityId, userId: f.id.bare },
    });
    await f.db.userRoles.create({
      data: { communityId, userId: f.id.outsider, roleId: roleA },
    });
  });

  afterAll(async () => {
    await f.app.close();
  });

  describe('GET /membership/channel/:channelId/viewers', () => {
    let privateId: string;

    beforeAll(async () => {
      privateId = await channel(true, ['listed', 'a', 'outsider']);
    });

    it('lists the member list plus an instance owner who is a community member', async () => {
      const res = await viewers('listed', privateId).expect(200);
      const page = res.body as Page;
      expect(page.members.map((m) => m.userId).sort()).toEqual(
        ids('owner', 'listed', 'a'),
      );
      expect(page.continuationToken).toBeUndefined();
      const a = page.members.find((m) => m.userId === f.id.a)!;
      expect(a.roles!.map((r) => r.id)).toContain(roleA);
    });

    it('sends no sensitive user fields', async () => {
      await f.db.user.update({
        where: { id: f.id.a },
        data: { email: 'a@example.test', lastActiveAt: new Date() },
      });
      const res = await viewers('owner', privateId).expect(200);
      for (const member of (res.body as Page).members) {
        for (const field of SENSITIVE_USER_FIELDS) {
          expect(member.user).not.toHaveProperty(field);
        }
      }
    });

    it.each(['plain', 'boss', 'outsider'] as const)(
      'refuses %s, who cannot see the private channel',
      async (who) => {
        await viewers(who, privateId).expect(403);
      },
    );

    it('refuses someone a READ_CHANNEL overwrite hides a public channel from', async () => {
      const id = await channel(false);
      await f.db.channelPermissionOverwrite.create({
        data: {
          channelId: id,
          targetType: OverwriteTarget.ROLE,
          roleId: roleA,
          deny: [RbacActions.READ_CHANNEL],
        },
      });
      await viewers('a', id).expect(403);
      await viewers('plain', id).expect(200);
    });

    it('refuses a caller without a token, and a non-member of a public channel', async () => {
      const id = await channel(false);
      await f.http().get(`/api/membership/channel/${id}/viewers`).expect(401);
      await viewers('outsider', id).expect(403);
    });

    it('is a 404 for a channel that does not exist (instance owner)', async () => {
      await viewers('owner', '00000000-0000-4000-8000-000000000000').expect(
        404,
      );
    });

    it('returns everyone exactly once across pages, also with equal join times', async () => {
      await f.db.membership.updateMany({
        where: { communityId },
        data: { joinedAt: new Date('2030-01-01') },
      });
      const id = await channel(false);
      for (const limit of [1, 3, 8, 100]) {
        const seen = await allPages('plain', id, limit);
        expect([...seen].sort()).toEqual(
          ids('owner', 'boss', 'plain', 'a', 'b', 'ab', 'listed', 'bare'),
        );
      }
    });

    it('skips nobody when the last person of a page loses access', async () => {
      const id = await channel(true, ['plain', 'a', 'b', 'ab', 'listed']);
      const first = (await viewers('owner', id, '?limit=2').expect(200))
        .body as Page;
      const last = first.members[1].userId;
      await f.db.channelMembership.deleteMany({
        where: { channelId: id, userId: last },
      });
      const rest = (
        await viewers(
          'owner',
          id,
          `?limit=100&continuationToken=${first.continuationToken}`,
        ).expect(200)
      ).body as Page;
      const seen = [...first.members, ...rest.members].map((m) => m.userId);
      expect(seen.sort()).toEqual(
        ids('owner', 'plain', 'a', 'b', 'ab', 'listed'),
      );
    });

    it.each([false, true])(
      'goes on after the last person of a page leaves (private: %s)',
      async (isPrivate) => {
        const everyone: Who[] = ['plain', 'a', 'b', 'ab', 'listed'];
        const id = await channel(isPrivate, isPrivate ? everyone : []);
        const first = (await viewers('owner', id, '?limit=2').expect(200))
          .body as Page;
        const last = first.members[1].userId;
        const where = { userId_communityId: { userId: last, communityId } };
        const row = await f.db.membership.findUniqueOrThrow({ where });
        await f.db.membership.delete({ where });
        try {
          const rest = (
            await viewers(
              'owner',
              id,
              `?limit=100&continuationToken=${first.continuationToken}`,
            ).expect(200)
          ).body as Page;
          const seen = [...first.members, ...rest.members].map((m) => m.userId);
          const all: Who[] = isPrivate
            ? ['owner', ...everyone]
            : ['owner', 'boss', ...everyone, 'bare'];
          expect(seen.sort()).toEqual(ids(...all));
        } finally {
          await f.db.membership.create({ data: row });
        }
      },
    );

    it('neither skips nor doubles rows that joined within one millisecond', async () => {
      // joinedAt is TIMESTAMP(3): microseconds are rounded away on write, so
      // these store as equal or neighbouring milliseconds
      const times: [Who, string][] = [
        ['owner', '000100'],
        ['boss', '000200'],
        ['plain', '000400'],
        ['a', '000600'],
        ['b', '000900'],
        ['ab', '001100'],
        ['listed', '001200'],
        ['bare', '001400'],
      ];
      for (const [who, micros] of times) {
        await f.db.$executeRawUnsafe(
          `UPDATE "Membership" SET "joinedAt" = '2031-01-01 00:00:00.${micros}' WHERE "userId" = '${f.id[who]}' AND "communityId" = '${communityId}'`,
        );
      }
      const id = await channel(false);
      for (const limit of [1, 2, 3]) {
        const seen = await allPages('plain', id, limit);
        expect([...seen].sort()).toEqual(ids(...times.map(([who]) => who)));
      }
    });

    it('accepts a bare membership id as the token, while the row exists', async () => {
      const id = await channel(false);
      const first = (await viewers('owner', id, '?limit=2').expect(200))
        .body as Page;
      const bare = first.continuationToken!.split('_')[1];
      const query = (token: string) => `?limit=100&continuationToken=${token}`;
      const viaBare = await viewers('owner', id, query(bare)).expect(200);
      const viaToken = await viewers(
        'owner',
        id,
        query(first.continuationToken!),
      ).expect(200);
      expect(viaBare.body).toEqual(viaToken.body);
    });

    it.each([
      '00000000-0000-4000-8000-000000000000',
      'not%20a%20token',
      'abc%00',
      '1_abc%00',
      '999999999999999_abc',
      'a&continuationToken=b',
    ])('answers 400 to the token %s', async (token) => {
      const id = await channel(false);
      const query = `?continuationToken=${token}`;
      await viewers('owner', id, query).expect(400);
      await f
        .http()
        .get(`/api/membership/community/${communityId}${query}`)
        .set('Authorization', f.bearer('owner'))
        .expect(400);
    });

    it('reports restricted in the channel capabilities', async () => {
      const open = await channel(false);
      for (const [id, restricted] of [
        [open, false],
        [privateId, true],
      ] as const) {
        const res = await f
          .http()
          .get(`/api/channels/${id}/permissions/me`)
          .set('Authorization', f.bearer('listed'))
          .expect(200);
        expect((res.body as { restricted: boolean }).restricted).toBe(
          restricted,
        );
      }
    });
  });

  describe('agreement with the permission check', () => {
    // A row can't both allow and deny an action (a database constraint)
    type Row = 'none' | 'allow' | 'deny';
    const data = (row: Row) => ({
      allow: row === 'allow' ? [RbacActions.READ_CHANNEL] : [],
      deny: row === 'deny' ? [RbacActions.READ_CHANNEL] : [],
    });

    const combos: {
      isPrivate: boolean;
      everyone: Row;
      a: Row;
      b: Row;
      member: Row;
    }[] = [];
    for (const isPrivate of [false, true])
      for (const everyone of ['none', 'allow', 'deny'] as const)
        for (const a of ['none', 'allow', 'deny'] as const)
          for (const b of ['none', 'allow', 'deny'] as const)
            for (const member of ['none', 'allow', 'deny'] as const)
              combos.push({ isPrivate, everyone, a, b, member });

    it(`viewerUserIds equals the per-user checks in all ${combos.length} setups`, async () => {
      const members: Who[] = WHO.filter((w) => w !== 'outsider');
      const mismatches: string[] = [];
      for (const [index, combo] of combos.entries()) {
        const id = await channel(combo.isPrivate, ['listed', 'ab', 'outsider']);
        const rows = [
          { targetType: OverwriteTarget.EVERYONE, ...data(combo.everyone) },
          {
            targetType: OverwriteTarget.ROLE,
            roleId: roleA,
            ...data(combo.a),
          },
          {
            targetType: OverwriteTarget.ROLE,
            roleId: roleB,
            ...data(combo.b),
          },
          // The member override goes to one listed and one unlisted person
          ...(['ab', 'plain', 'outsider'] as const).map((who) => ({
            targetType: OverwriteTarget.MEMBER,
            userId: f.id[who],
            ...data(combo.member),
          })),
        ].filter((r) => r.allow.length + r.deny.length > 0);
        await f.db.channelPermissionOverwrite.createMany({
          data: rows.map((r) => ({ channelId: id, ...r })),
        });

        const listed = new Set(await access.viewerUserIds(id));
        expect(listed.has(f.id.outsider)).toBe(false);
        // The paged endpoint too, over every fifth setup
        if (index % 5 === 0) {
          const paged = await allPages('owner', id, 3);
          if (paged.sort().join() !== [...listed].sort().join()) {
            mismatches.push(`${JSON.stringify(combo)}: paged`);
          }
        }
        for (const who of members) {
          const viaAccess = await access.canViewChannel(f.id[who], id);
          if (listed.has(f.id[who]) !== viaAccess) {
            mismatches.push(`${JSON.stringify(combo)} ${who}: canView`);
          }
          // The guard's check also needs READ_CHANNEL from a role, and does
          // not know the instance owner (RbacGuard skips it for them)
          if (who === 'owner' || who === 'bare') continue;
          const viaGuard = await permissions.verifyActionsForUserAndResource(
            f.id[who],
            id,
            RbacResourceType.CHANNEL,
            [RbacActions.READ_CHANNEL],
          );
          if (listed.has(f.id[who]) !== viaGuard) {
            mismatches.push(`${JSON.stringify(combo)} ${who}: guard`);
          }
        }
        await f.db.channel.delete({ where: { id } });
      }
      expect(mismatches).toEqual([]);
    }, 300000);

    const publicCombos = combos.filter((c) => !c.isPrivate);
    it(`turning private shows nobody a channel they couldn't see, in all ${publicCombos.length} setups`, async () => {
      const gained: string[] = [];
      for (const combo of publicCombos) {
        // Everyone is on the member list, as after joining general
        const id = await channel(false, [...WHO]);
        const rows = [
          { targetType: OverwriteTarget.EVERYONE, ...data(combo.everyone) },
          { targetType: OverwriteTarget.ROLE, roleId: roleA, ...data(combo.a) },
          { targetType: OverwriteTarget.ROLE, roleId: roleB, ...data(combo.b) },
          ...(['ab', 'plain'] as const).map((who) => ({
            targetType: OverwriteTarget.MEMBER,
            userId: f.id[who],
            ...data(combo.member),
          })),
        ].filter((r) => r.allow.length + r.deny.length > 0);
        await f.db.channelPermissionOverwrite.createMany({
          data: rows.map((r) => ({ channelId: id, ...r })),
        });

        const before = new Set(await access.viewerUserIds(id));
        await f
          .http()
          .patch(`/api/channels/${id}`)
          .set('Authorization', f.bearer('owner'))
          .send({ isPrivate: true })
          .expect(200);
        const after = await access.viewerUserIds(id);
        for (const userId of after) {
          if (!before.has(userId)) {
            const who = WHO.find((w) => f.id[w] === userId);
            gained.push(`${JSON.stringify(combo)} ${who}`);
          }
        }
        await f.db.channel.delete({ where: { id } });
      }
      expect(gained).toEqual([]);
    }, 300000);
  });
});
