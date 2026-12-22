import { Server } from 'http';
import { AddressInfo } from 'net';
import type { Server as IoServer } from 'socket.io';
import { io, Socket } from 'socket.io-client';
import { Prisma, RbacActions } from '@prisma/client';
import { ServerEvents } from '@semaphore-chat/shared';
import { RoomName } from '@/common/utils/room-name.util';
import type { AuthenticatedSocket } from '@/common/utils/socket.utils';
import { RoomsService } from '@/rooms/rooms.service';
import { WebsocketService } from '@/websocket/websocket.service';
import { authzFixture, AuthzFixture, unique } from './helpers/authz-fixture';
import { loginUser } from './helpers/e2e-app';
import { lockHarness } from './helpers/lock-harness';

/**
 * Roles allowed or denied View on a channel (#1306): what the person loses or
 * gains, on their connected socket and over REST, and who may change it.
 *
 * owner     instance owner
 * boss      Community Admin
 * manager   Member plus `managerRole` (manages permissions and roles)
 * member    Member plus `subject`, the role the tests deny or allow
 * newcomer  joins during a test
 */
const WHO = ['owner', 'boss', 'manager', 'member', 'newcomer'] as const;
type Who = (typeof WHO)[number];

const VIEW = RbacActions.READ_CHANNEL;

describe('Channel role visibility (e2e)', () => {
  let f: AuthzFixture<Who>;
  let url: string;
  let communityId: string;
  let memberRole: string;
  let subject: string;
  let managerRole: string;
  let generalChannel: string;

  const { hold, waitBlocked } = lockHarness(() => f.db);

  const events: { who: Who; event: string; payload: unknown }[] = [];
  const sockets: Socket[] = [];

  const as = (who: Who) => ({
    get: (path: string) =>
      f.http().get(`/api${path}`).set('Authorization', f.bearer(who)),
    post: (path: string, body?: object) =>
      f
        .http()
        .post(`/api${path}`)
        .set('Authorization', f.bearer(who))
        .send(body),
    put: (path: string, body?: object) =>
      f
        .http()
        .put(`/api${path}`)
        .set('Authorization', f.bearer(who))
        .send(body),
    patch: (path: string, body?: object) =>
      f
        .http()
        .patch(`/api${path}`)
        .set('Authorization', f.bearer(who))
        .send(body),
    delete: (path: string) =>
      f.http().delete(`/api${path}`).set('Authorization', f.bearer(who)),
  });

  /** Bounded poll: role events are handled after the response. */
  async function until(
    condition: () => boolean | Promise<boolean>,
    what: string,
  ): Promise<void> {
    const deadline = Date.now() + 10000;
    while (!(await condition())) {
      if (Date.now() > deadline) throw new Error(`timed out: ${what}`);
      await new Promise((r) => setTimeout(r, 20));
    }
  }

  const got = (who: Who, event: string, channelId: string) =>
    events.some(
      (e) =>
        e.who === who &&
        e.event === event &&
        (e.payload as { channelId?: string }).channelId === channelId,
    );

  async function connect(who: Who) {
    const login = await loginUser(f.app, `roleview-${who}`, 'Password123!');
    const client = io(url, {
      transports: ['websocket'],
      reconnection: false,
      auth: { token: `Bearer ${login.accessToken}` },
    });
    client.onAny((event: string, payload: unknown) => {
      events.push({ who, event, payload });
    });
    await new Promise<void>((resolve, reject) => {
      client.once('connect', () => resolve());
      client.once('connect_error', reject);
    });
    sockets.push(client);
    const server: IoServer = f.app.get(WebsocketService)['server'];
    await f.app
      .get(RoomsService)
      .joinAllUserRooms(
        server.of('/').sockets.get(client.id!) as AuthenticatedSocket,
      );
  }

  let fence = 0;
  /**
   * Sends a message as the owner and tells whether `who` got it. An event sent
   * to their own room afterwards arrives after it, so its absence is settled.
   */
  async function receives(who: Who, channelId: string): Promise<boolean> {
    const text = unique('msg');
    await as('owner')
      .post('/messages', {
        channelId,
        spans: [{ type: 'PLAINTEXT', text }],
        attachments: [],
      })
      .expect(201);
    const marker = `fence-${++fence}`;
    f.app
      .get(WebsocketService)
      .sendToRoom(
        RoomName.user(f.id[who]),
        ServerEvents.PRIVATE_CHANNEL_ADDED,
        { communityId, channelId: marker },
      );
    await until(
      () => got(who, ServerEvents.PRIVATE_CHANNEL_ADDED, marker),
      'fence',
    );
    return events.some(
      (e) => e.who === who && JSON.stringify(e.payload).includes(text),
    );
  }

  const createChannel = async (isPrivate = false) => {
    const res = await as('owner')
      .post('/channels', {
        name: unique('rv'),
        communityId,
        type: 'TEXT',
        isPrivate,
      })
      .expect(201);
    return (res.body as { id: string }).id;
  };

  type Row = {
    targetType: 'EVERYONE' | 'ROLE';
    roleId?: string;
    allow: RbacActions[];
    deny: RbacActions[];
  };
  const denyView = (roleId: string): Row => ({
    targetType: 'ROLE',
    roleId,
    allow: [],
    deny: [VIEW],
  });
  const allowView = (roleId: string): Row => ({
    targetType: 'ROLE',
    roleId,
    allow: [VIEW],
    deny: [],
  });
  const save = (
    who: Who,
    channelId: string,
    overwrites: Row[],
    extra: object = { includesView: true },
  ) =>
    as(who).put(`/channels/${channelId}/overwrites`, {
      preset: 'CUSTOM',
      overwrites,
      ...extra,
    });

  const assign = (who: Who, target: Who, roleId: string) =>
    as(who).post(`/roles/community/${communityId}/assign`, {
      userId: f.id[target],
      roleId,
    });
  const unassign = (who: Who, target: Who, roleId: string) =>
    as(who).delete(
      `/roles/community/${communityId}/users/${f.id[target]}/roles/${roleId}`,
    );

  /** The ids of the channels in each of the member's listings. */
  const listedIn = async (who: Who, channelId: string) => {
    const has = (body: unknown) => JSON.stringify(body).includes(channelId);
    const answers = await Promise.all(
      [
        `/channels/community/${communityId}`,
        `/channels/community/${communityId}/mentionable`,
        `/channels/community/${communityId}/permissions/me`,
        `/read-receipts/unread-counts`,
        `/messages/search/community/${communityId}?q=findme`,
        `/notifications`,
      ].map((path) => as(who).get(path).expect(200)),
    );
    return answers.map((res) => has(res.body));
  };

  beforeAll(async () => {
    f = await authzFixture('roleview', WHO);
    await f.app.listen(0, '127.0.0.1');
    const server = f.app.getHttpServer() as unknown as Server;
    url = `http://127.0.0.1:${(server.address() as AddressInfo).port}`;

    const community = await f.community();
    communityId = community.id;
    memberRole = community.memberRole;
    generalChannel = community.generalChannel;
    await f.join(communityId, 'boss', 'manager', 'member');
    await f.give(communityId, 'boss', community.adminRole);
    managerRole = await f.customRole(
      communityId,
      // Above Member (100), below Moderator
      50,
      [
        VIEW,
        RbacActions.READ_MESSAGE,
        RbacActions.CREATE_MESSAGE,
        RbacActions.ATTACH_FILES,
        RbacActions.MANAGE_CHANNEL_PERMISSIONS,
        RbacActions.UPDATE_CHANNEL,
        RbacActions.UPDATE_MEMBER,
        RbacActions.CREATE_MEMBER,
      ],
      'manager',
    );
    subject = await f.customRole(communityId, 500, [], 'subject');
    await f.give(communityId, 'manager', managerRole);
    await f.give(communityId, 'member', subject);
    await connect('owner');
    await connect('member');
  });

  afterAll(async () => {
    for (const client of sockets) client.close();
    // Role events are handled after the response: closing under a handler that
    // is still querying fails whichever suite runs next
    await until(async () => {
      const [{ busy }] = await f.db.$queryRaw<{ busy: number }[]>`
        SELECT count(*)::int AS busy FROM pg_stat_activity
        WHERE datname = current_database() AND pid <> pg_backend_pid()
          AND (state <> 'idle'
            OR state_change > now() - interval '500 milliseconds')`;
      return busy === 0;
    }, 'database quiet');
    await f?.app.close();
  });

  it('a role denied View loses a public channel everywhere, at once', async () => {
    const id = await createChannel();
    const file = await f.db.file.create({
      data: {
        filename: 'x.png',
        mimeType: 'image/png',
        fileType: 'IMAGE',
        size: 1,
        checksum: 'e2e',
        uploadedById: f.id.owner,
        resourceType: 'MESSAGE_ATTACHMENT',
        storagePath: `e2e/${unique('f')}`,
      },
    });
    const sent = await as('owner')
      .post('/messages', {
        channelId: id,
        spans: [{ type: 'PLAINTEXT', text: 'findme' }],
        attachments: [],
      })
      .expect(201);
    const messageId = (sent.body as { id: string }).id;
    await f.db.messageAttachment.create({
      data: { messageId, fileId: file.id, position: 0 },
    });
    await f.db.file.update({
      where: { id: file.id },
      data: { fileMessageId: messageId },
    });
    const reads = [
      `/channels/${id}`,
      `/messages/channel/${id}`,
      `/messages/${messageId}`,
      `/messages/search/channel/${id}?q=findme`,
      `/threads/${messageId}/replies`,
      `/moderation/pins/${id}`,
      `/membership/channel/${id}/viewers`,
      `/file/${file.id}/metadata`,
    ];
    expect(await receives('member', id)).toBe(true);
    for (const path of reads) await as('member').get(path).expect(200);
    expect(await listedIn('member', id)).toEqual(
      expect.arrayContaining([true]),
    );

    await save('owner', id, [denyView(subject)]).expect(200);

    await until(
      () => got('member', ServerEvents.CHANNEL_PERMISSIONS_UPDATED, id),
      'the member hears of the change',
    );
    expect(await receives('member', id)).toBe(false);
    for (const path of reads) {
      const res = await as('member').get(path);
      expect([path, res.status]).toEqual([path, 403]);
    }
    expect(await listedIn('member', id)).toEqual(Array(6).fill(false));
    await as('member')
      .get(`/read-receipts/unread-count?channelId=${id}`)
      .expect(404);
    await as('member')
      .post('/messages/reactions', { messageId, emoji: '👍' })
      .expect(403);
    await as('member')
      .post(`/threads/${messageId}/replies`, {
        spans: [{ type: 'PLAINTEXT', text: 'no' }],
        attachments: [],
      })
      .expect(403);
    // Everyone else still has it
    expect(await receives('owner', id)).toBe(true);
    await as('boss').get(`/messages/channel/${id}`).expect(200);
  });

  it('a mention does not notify someone whose role is denied View', async () => {
    const id = await createChannel();
    await save('owner', id, [denyView(subject)]).expect(200);
    const res = await as('owner')
      .post('/messages', {
        channelId: id,
        spans: ['member', 'boss'].map((who) => ({
          type: 'USER_MENTION',
          userId: f.id[who as Who],
          text: '@x',
        })),
        attachments: [],
      })
      .expect(201);
    const messageId = (res.body as { id: string }).id;
    await until(
      async () =>
        (await f.db.notification.count({
          where: { messageId, userId: f.id.boss },
        })) > 0,
      'the control mention',
    );
    expect(
      await f.db.notification.count({
        where: { messageId, userId: f.id.member },
      }),
    ).toBe(0);
  });

  it('a role allowed View opens a private channel; taking the role closes it', async () => {
    const opener = await f.customRole(communityId, 600, [], unique('opener'));
    const id = await createChannel(true);
    await save('owner', id, [allowView(opener)]).expect(200);
    expect(await receives('member', id)).toBe(false);
    await as('member').get(`/messages/channel/${id}`).expect(403);

    await assign('owner', 'member', opener).expect(204);
    await until(
      () => got('member', ServerEvents.PRIVATE_CHANNEL_ADDED, id),
      'added',
    );
    expect(await receives('member', id)).toBe(true);
    await as('member').get(`/messages/channel/${id}`).expect(200);
    expect((await listedIn('member', id))[0]).toBe(true);

    await unassign('owner', 'member', opener).expect(204);
    await until(
      () => got('member', ServerEvents.PRIVATE_CHANNEL_REMOVED, id),
      'removed',
    );
    expect(await receives('member', id)).toBe(false);
    await as('member').get(`/messages/channel/${id}`).expect(403);
    expect(await listedIn('member', id)).toEqual(Array(6).fill(false));
  });

  it('giving a role that is denied View takes the channel away at once', async () => {
    const closer = await f.customRole(communityId, 601, [], unique('closer'));
    const id = await createChannel();
    await save('owner', id, [denyView(closer)]).expect(200);
    expect(await receives('member', id)).toBe(true);

    await assign('owner', 'member', closer).expect(204);
    await until(
      () => got('member', ServerEvents.PRIVATE_CHANNEL_REMOVED, id),
      'removed',
    );
    expect(await receives('member', id)).toBe(false);

    await unassign('owner', 'member', closer).expect(204);
    await until(
      () => got('member', ServerEvents.PRIVATE_CHANNEL_ADDED, id),
      'back',
    );
    expect(await receives('member', id)).toBe(true);
  });

  it('a manager outside a private channel cannot let themselves in', async () => {
    const opener = await f.customRole(communityId, 602, [], unique('opener'));
    const id = await createChannel(true);
    await save('owner', id, [allowView(opener)]).expect(200);

    await save('manager', id, [
      allowView(opener),
      allowView(managerRole),
    ]).expect(403);
    await save('manager', id, []).expect(403);
    await assign('manager', 'manager', opener).expect(403);
    await as('manager')
      .patch(`/channels/${id}`, { isPrivate: false })
      .expect(403);
    await as('manager')
      .post('/channel-membership', { userId: f.id.manager, channelId: id })
      .expect(403);
    await as('manager').get(`/messages/channel/${id}`).expect(403);
    // An old-style save changes no View entry, so it stays allowed
    await save('manager', id, [], {}).expect(200);
    await as('manager').get(`/messages/channel/${id}`).expect(403);
  });

  it('a manager cannot lift the restriction by taking the role from someone', async () => {
    const closer = await f.customRole(communityId, 603, [], unique('closer'));
    const id = await createChannel();
    await save('owner', id, [denyView(closer), denyView(managerRole)]).expect(
      200,
    );
    await assign('owner', 'member', closer).expect(204);

    await unassign('manager', 'member', closer).expect(403);
    await unassign('owner', 'member', closer).expect(204);
  });

  it('a save may not hide the channel from the saver or from people above', async () => {
    const id = await createChannel();
    const bosses = await f.customRole(communityId, 700, [], unique('bosses'));
    await f.give(communityId, 'boss', bosses);

    // Their own role, then one an admin holds
    await save('manager', id, [denyView(managerRole)]).expect(403);
    await save('manager', id, [denyView(bosses)]).expect(403);
    // Only a member ranked below them holds this one
    await save('manager', id, [denyView(subject)]).expect(200);
  });

  it('counts people who see a channel through a role when privacy changes', async () => {
    const id = await createChannel(true);
    await as('owner')
      .post('/channel-membership', { userId: f.id.manager, channelId: id })
      .expect(201);
    const adminRole = (
      await f.db.role.findFirstOrThrow({
        where: { communityId, name: 'Community Admin' },
      })
    ).id;
    // boss sees it through a role only: publishing would open it over them
    await save('owner', id, [allowView(adminRole)]).expect(200);
    await as('manager')
      .patch(`/channels/${id}`, { isPrivate: false })
      .expect(403);
  });

  it('a new member whose default role is denied never joins the room', async () => {
    const id = await createChannel();
    await save('owner', id, [denyView(memberRole)]).expect(200);
    await connect('newcomer');

    await f.join(communityId, 'newcomer');
    await until(
      () =>
        events.some(
          (e) =>
            e.who === 'newcomer' &&
            e.event === String(ServerEvents.MEMBER_ADDED_TO_COMMUNITY),
        ),
      'joined',
    );

    expect(await receives('newcomer', id)).toBe(false);
    await as('newcomer').get(`/messages/channel/${id}`).expect(403);
    // Reconnecting does not let them in either
    await connect('newcomer');
    expect(await receives('newcomer', id)).toBe(false);
  });

  it('an old-style save without includesView keeps a View deny', async () => {
    const id = await createChannel();
    await save('owner', id, [denyView(subject)]).expect(200);

    const res = await save(
      'owner',
      id,
      [{ targetType: 'EVERYONE', allow: [], deny: ['CREATE_MESSAGE'] }],
      {},
    ).expect(200);

    expect((res.body as { overwrites: Row[] }).overwrites).toContainEqual(
      expect.objectContaining({ roleId: subject, deny: [VIEW] }),
    );
    await as('member').get(`/channels/${id}`).expect(403);
    // EVERYONE never carries View
    await save('owner', id, [
      { targetType: 'EVERYONE', allow: [], deny: [VIEW] },
    ]).expect(400);
  });

  // Turning a channel private must not show it to anyone who couldn't see it
  const hiddenStaysHidden = async (id: string) => {
    await as('member').get(`/messages/channel/${id}`).expect(403);
    expect(await receives('member', id)).toBe(false);
    await as('owner').patch(`/channels/${id}`, { isPrivate: true }).expect(200);
    await as('member').get(`/messages/channel/${id}`).expect(403);
    expect(await receives('member', id)).toBe(false);
    expect((await listedIn('member', id))[0]).toBe(false);
  };

  it('turning general private does not give it back to a denied role', async () => {
    // Everyone who joined is on general's member list
    expect(
      await f.db.channelMembership.count({
        where: { channelId: generalChannel, userId: f.id.member },
      }),
    ).toBe(1);
    await save('owner', generalChannel, [denyView(subject)]).expect(200);
    await hiddenStaysHidden(generalChannel);
    // Those who saw it keep their place on the list
    await as('boss').get(`/messages/channel/${generalChannel}`).expect(200);
  });

  it('private, public, denied, private again: the old list row does not come back', async () => {
    const id = await createChannel(true);
    await as('owner')
      .post('/channel-membership', { userId: f.id.member, channelId: id })
      .expect(201);
    await as('owner')
      .patch(`/channels/${id}`, { isPrivate: false })
      .expect(200);
    await save('owner', id, [denyView(subject)]).expect(200);
    await hiddenStaysHidden(id);
  });

  describe('a save overtaken by the saver losing the channel', () => {
    const listManager = async (channelId: string) =>
      as('owner')
        .post('/channel-membership', { userId: f.id.manager, channelId })
        .expect(201);

    /** As channel-membership remove(): channel lock, then the row goes. */
    const removing = (channelId: string) =>
      hold(async (tx) => {
        await tx.$queryRaw`SELECT 1 FROM "Channel" WHERE "id" = ${channelId} FOR SHARE`;
        await tx.channelMembership.delete({
          where: {
            userId_channelId: { userId: f.id.manager, channelId },
          },
        });
      });

    /** Send now; wait until it has answered or is waiting for the lock. */
    const startAndSettle = async (req: PromiseLike<{ status: number }>) => {
      let answered = false;
      const res = Promise.resolve(req).then((r) => {
        answered = true;
        return r.status;
      });
      await Promise.race([res, waitBlocked(1).catch(() => undefined)]);
      return { res, answered: () => answered };
    };

    it('an overwrite save is refused', async () => {
      const id = await createChannel(true);
      await listManager(id);
      const removal = removing(id);
      await removal.locked;
      const saving = await startAndSettle(
        save('manager', id, [allowView(managerRole)]),
      );
      await removal.release();
      expect(await saving.res).toBe(403);
      await as('manager').get(`/messages/channel/${id}`).expect(403);
    });

    it('handing out a role that opens it is refused', async () => {
      const opener = await f.customRole(communityId, 611, [], unique('o'));
      const id = await createChannel(true);
      await save('owner', id, [allowView(opener)]).expect(200);
      await listManager(id);
      const removal = removing(id);
      await removal.locked;
      const give = await startAndSettle(assign('manager', 'manager', opener));
      await removal.release();
      expect(await give.res).toBe(403);
      await as('manager').get(`/messages/channel/${id}`).expect(403);
    });

    it('taking a role that hides it is refused', async () => {
      const closer = await f.customRole(communityId, 612, [], unique('c'));
      const id = await createChannel(true);
      await save('owner', id, [denyView(closer)]).expect(200);
      await assign('owner', 'member', closer).expect(204);
      await listManager(id);
      const removal = removing(id);
      await removal.locked;
      const take = await startAndSettle(unassign('manager', 'member', closer));
      await removal.release();
      expect(await take.res).toBe(403);
    });

    /** The test holds the channel; `change` commits while the request waits. */
    const overtaken = async (
      channelId: string,
      request: () => PromiseLike<{ status: number }>,
      change: (tx: Prisma.TransactionClient) => Promise<unknown>,
    ) => {
      const gate = hold(
        (tx) =>
          tx.$queryRaw`SELECT 1 FROM "Channel" WHERE "id" = ${channelId} FOR UPDATE`,
      );
      await gate.locked;
      const sent = await startAndSettle(request());
      await gate.release(change);
      return sent.res;
    };

    const unlist = (channelId: string) => (tx: Prisma.TransactionClient) =>
      tx.channelMembership.delete({
        where: { userId_channelId: { userId: f.id.manager, channelId } },
      });

    it('adding themselves back is refused', async () => {
      const id = await createChannel(true);
      await listManager(id);
      const add = () =>
        as('manager').post('/channel-membership', {
          userId: f.id.manager,
          channelId: id,
        });
      expect(await overtaken(id, add, unlist(id))).toBe(403);
      await as('manager').get(`/messages/channel/${id}`).expect(403);
    });

    it('adding someone while the removal is still open is refused', async () => {
      const id = await createChannel(true);
      await listManager(id);
      const removal = removing(id);
      await removal.locked;
      const adding = await startAndSettle(
        as('manager').post('/channel-membership', {
          userId: f.id.member,
          channelId: id,
        }),
      );
      await removal.release();
      expect(await adding.res).toBe(403);
      await as('member').get(`/messages/channel/${id}`).expect(403);
    });

    it('making it public is refused', async () => {
      const id = await createChannel(true);
      await listManager(id);
      // Nobody ranked above the manager is on the list to refuse it instead
      await f.db.channelMembership.deleteMany({
        where: { channelId: id, userId: f.id.owner },
      });
      const publish = () =>
        as('manager').patch(`/channels/${id}`, { isPrivate: false });
      expect(await overtaken(id, publish, unlist(id))).toBe(403);
      await as('member').get(`/messages/channel/${id}`).expect(403);
    });

    it('making it public is refused once someone higher is on the list', async () => {
      const id = await createChannel(true);
      await listManager(id);
      await f.db.channelMembership.deleteMany({
        where: { channelId: id, userId: f.id.owner },
      });
      const publish = () =>
        as('manager').patch(`/channels/${id}`, { isPrivate: false });
      const listBoss = (tx: Prisma.TransactionClient) =>
        tx.channelMembership.create({
          data: { userId: f.id.boss, channelId: id },
        });
      expect(await overtaken(id, publish, listBoss)).toBe(403);
      await as('member').get(`/messages/channel/${id}`).expect(403);
    });

    it('removing someone from the member list takes the channel lock', async () => {
      const id = await createChannel(true);
      await listManager(id);
      const gate = hold(
        (tx) =>
          tx.$queryRaw`SELECT 1 FROM "Channel" WHERE "id" = ${id} FOR UPDATE`,
      );
      await gate.locked;
      const removal = await startAndSettle(
        as('owner').delete(
          `/channel-membership/channel/${id}/user/${f.id.manager}`,
        ),
      );
      expect(removal.answered()).toBe(false);
      await gate.release();
      expect(await removal.res).toBeLessThan(300);
    });
  });

  it('a role being assigned is not deleted under the assignment', async () => {
    const role = await f.customRole(communityId, 620, [], unique('doomed'));
    const id = await createChannel();
    await save('owner', id, [denyView(role)]).expect(200);
    const assigning = hold((tx) =>
      tx.userRoles.create({
        data: {
          userId: f.id.member,
          communityId,
          roleId: role,
          isInstanceRole: false,
        },
      }),
    );
    await assigning.locked;
    const deletion = Promise.resolve(
      as('owner').delete(`/roles/community/${communityId}/${role}`),
    ).then((r) => r.status);
    await waitBlocked(1);
    await assigning.release();

    expect(await deletion).toBe(400);
    await as('member').get(`/messages/channel/${id}`).expect(403);
  });

  it("two admins lifting each other's restriction at once both finish", async () => {
    const adminRole = (
      await f.db.role.findFirstOrThrow({
        where: { communityId, name: 'Community Admin' },
      })
    ).id;
    await f.give(communityId, 'manager', adminRole);
    // Different channels, so no channel lock orders the two removals
    const onBoss = await f.customRole(communityId, 630, [], unique('b'));
    const onManager = await f.customRole(communityId, 631, [], unique('m'));
    for (const role of [onBoss, onManager]) {
      const id = await createChannel();
      await save('owner', id, [denyView(role)]).expect(200);
    }
    await assign('owner', 'boss', onBoss).expect(204);
    await assign('owner', 'manager', onManager).expect(204);

    const gate = hold(
      (tx) =>
        tx.$queryRaw`SELECT 1 FROM "UserRoles" WHERE "roleId" = ${adminRole} FOR SHARE`,
    );
    await gate.locked;
    const both = [
      unassign('boss', 'manager', onManager),
      unassign('manager', 'boss', onBoss),
    ].map((req) => Promise.resolve(req).then((r) => r.status));
    await waitBlocked(2);
    await gate.release();

    expect(await Promise.all(both)).toEqual([204, 204]);
    await f.db.userRoles.deleteMany({
      where: { userId: f.id.manager, roleId: adminRole },
    });
  });
});
