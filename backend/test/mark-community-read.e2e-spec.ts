import type { Server as HttpServer } from 'http';
import { AddressInfo } from 'net';
import { io, Socket } from 'socket.io-client';
import { NotificationType } from '@prisma/client';
import { ServerEvents } from '@semaphore-chat/shared';
import type { Server } from 'socket.io';
import { RoomsService } from '@/rooms/rooms.service';
import { WebsocketService } from '@/websocket/websocket.service';
import type { AuthenticatedSocket } from '@/common/utils/socket.utils';
import { authzFixture, AuthzFixture } from './helpers/authz-fixture';

/**
 * Marking a whole community read, and listing all channel notification
 * overrides: both cover exactly the channels the user can see.
 */
describe('Mark a community read and list channel overrides (e2e)', () => {
  const names = ['owner', 'member', 'outsider'] as const;
  type Who = (typeof names)[number];
  let f: AuthzFixture<Who>;
  let communityId: string;
  let general: string;
  let other: string;
  let empty: string;
  let secret: string;
  let otherNewest: string;
  let socket: Socket;
  let memberToken: string;
  const received: { event: string; payload: Record<string, unknown> }[] = [];

  const markRead = (who: Who, community = communityId) =>
    f
      .http()
      .post(`/api/read-receipts/communities/${community}/mark-read`)
      .set('Authorization', f.bearer(who));

  const channel = async (name: string, isPrivate = false) =>
    (
      await f.db.channel.create({
        data: { name, communityId, type: 'TEXT', isPrivate },
      })
    ).id;

  const message = async (
    channelId: string,
    minutesAgo: number,
    parentMessageId?: string,
  ) =>
    (
      await f.db.message.create({
        data: {
          channelId,
          authorId: f.id.owner,
          parentMessageId,
          sentAt: new Date(Date.now() - minutesAgo * 60_000),
        },
      })
    ).id;

  const mention = (channelId: string) =>
    f.db.notification.create({
      data: {
        userId: f.id.member,
        type: NotificationType.USER_MENTION,
        channelId,
        authorId: f.id.owner,
      },
    });

  const receipt = (channelId: string) =>
    f.db.readReceipt.findUnique({
      where: { userId_channelId: { userId: f.id.member, channelId } },
    });

  /** Bounded poll until a statement is blocked on another's lock. */
  const lockWait = async () => {
    for (let i = 0; i < 100; i++) {
      const [{ waiting }] = await f.db.$queryRaw<{ waiting: boolean }[]>`
        SELECT EXISTS (
          SELECT 1 FROM pg_stat_activity
          WHERE wait_event_type = 'Lock' AND datname = current_database()
        ) AS waiting`;
      if (waiting) return;
      await new Promise((r) => setTimeout(r, 20));
    }
    throw new Error('The bulk mark never waited on the lock');
  };

  /** Bounded poll over what the second device has received. */
  const until = async (done: () => boolean) => {
    for (let i = 0; i < 100 && !done(); i++) {
      await new Promise((r) => setTimeout(r, 50));
    }
    expect(done()).toBe(true);
  };

  beforeAll(async () => {
    f = await authzFixture('mcr', names);
    const community = await f.community();
    communityId = community.id;
    general = community.generalChannel;
    await f.join(communityId, 'member');
    other = await channel('other');
    empty = await channel('empty');
    secret = await channel('secret', true);

    await message(general, 30);
    await message(other, 30);
    otherNewest = await message(other, 20);
    // A newer thread reply doesn't count as the channel's newest message
    await message(other, 1, otherNewest);
    await message(secret, 10);

    await f.app.listen(0, '127.0.0.1');
    const http = f.app.getHttpServer() as unknown as HttpServer;
    const { port } = http.address() as AddressInfo;
    memberToken = f.bearer('member').replace('Bearer ', '');
    socket = io(`http://127.0.0.1:${port}`, {
      transports: ['websocket'],
      auth: { token: `Bearer ${memberToken}` },
    });
    socket.onAny((event: string, payload: Record<string, unknown>) =>
      received.push({ event, payload }),
    );
    await new Promise<void>((resolve, reject) => {
      socket.once('connect', () => resolve());
      socket.once('connect_error', reject);
    });
    // Its user room, without waiting on the client's subscribe
    const server: Server = f.app.get(WebsocketService)['server'];
    await f.app
      .get(RoomsService)
      .joinAllUserRooms(
        server.of('/').sockets.get(socket.id!) as AuthenticatedSocket,
      );
  });

  afterAll(async () => {
    socket?.disconnect();
    await f.app.close();
  });

  it('refuses a non-member as other community endpoints do', async () => {
    const listing = await f
      .http()
      .get(`/api/channels/community/${communityId}`)
      .set('Authorization', f.bearer('outsider'));
    const res = await markRead('outsider');
    expect(res.status).toBe(403);
    expect(res.status).toBe(listing.status);
    expect(res.body).toEqual(listing.body);
  });

  it('marks every visible channel read and tells the other device', async () => {
    // The newer position, as another device's mark would leave it
    const newer = await message(general, 5);
    await f.db.readReceipt.create({
      data: {
        userId: f.id.member,
        channelId: general,
        lastReadMessageId: newer,
      },
    });
    await mention(other);
    await mention(empty);
    const hidden = await mention(secret);

    const res = await markRead('member').expect(200);

    expect(res.body).toEqual([
      {
        channelId: other,
        lastReadMessageId: otherNewest,
        lastReadAt: expect.any(String) as string,
      },
    ]);
    expect((await receipt(general))?.lastReadMessageId).toBe(newer);
    expect(await receipt(empty)).toBeNull();
    expect(await receipt(secret)).toBeNull();
    const unread = await f.db.notification.findMany({
      where: { userId: f.id.member, read: false },
    });
    expect(unread.map((n) => n.id)).toEqual([hidden.id]);

    const cleared = () =>
      received
        .filter((r) => r.event === String(ServerEvents.NOTIFICATIONS_READ))
        .map((r) => r.payload.channelId);
    await until(() => cleared().length === 2);
    expect(cleared().sort()).toEqual([other, empty].sort());
    await until(() =>
      received.some(
        (r) => r.event === String(ServerEvents.READ_RECEIPT_UPDATED),
      ),
    );
    const receipts = received.filter(
      (r) => r.event === String(ServerEvents.READ_RECEIPT_UPDATED),
    );
    expect(receipts.map((r) => r.payload.channelId)).toEqual([other]);
    expect(JSON.stringify(received)).not.toContain(secret);
  });

  it('never moves a position backwards under concurrent marks', async () => {
    for (let round = 0; round < 5; round++) {
      const next = await message(general, 4 - round * 0.5);
      await Promise.all([
        f
          .http()
          .post('/api/read-receipts/mark-read')
          .set('Authorization', f.bearer('member'))
          .send({ channelId: general, lastReadMessageId: next })
          .expect(200),
        markRead('member').expect(200),
        markRead('member').expect(200),
      ]);
      expect((await receipt(general))?.lastReadMessageId).toBe(next);
    }
  });

  it('keeps a position another transaction moved forward while it waited', async () => {
    const older = await message(empty, 9);
    await f.db.readReceipt.create({
      data: {
        userId: f.id.member,
        channelId: empty,
        lastReadMessageId: older,
      },
    });
    await message(empty, 8);
    let newer = '';
    let pending: Promise<unknown> | undefined;

    // Hold the receipt row, start the bulk mark, then commit a newer position
    await f.db.$transaction(async (tx) => {
      newer = (
        await tx.message.create({
          data: { channelId: empty, authorId: f.id.owner },
        })
      ).id;
      await tx.readReceipt.update({
        where: {
          userId_channelId: { userId: f.id.member, channelId: empty },
        },
        data: { lastReadMessageId: newer },
      });
      pending = markRead('member')
        .expect(200)
        .then((res) => res.body as unknown);
      await lockWait();
    });
    await pending;

    expect((await receipt(empty))?.lastReadMessageId).toBe(newer);
    await f.db.message.deleteMany({ where: { channelId: empty } });
  });

  it('retries when the newest message is deleted while it waits', async () => {
    const next = await message(empty, 8);
    const newest = await message(empty, 7);
    let pending: Promise<unknown> | undefined;

    // Delete the newest message, start the bulk mark, then commit the delete
    await f.db.$transaction(async (tx) => {
      await tx.message.delete({ where: { id: newest } });
      pending = markRead('member')
        .expect(200)
        .then((res) => res.body as unknown);
      await lockWait();
    });
    await pending;

    expect((await receipt(empty))?.lastReadMessageId).toBe(next);
    await f.db.message.deleteMany({ where: { channelId: empty } });
  });

  it('lists overrides for visible channels only', async () => {
    for (const channelId of [general, secret]) {
      await f.db.channelNotificationOverride.create({
        data: { userId: f.id.member, channelId, level: 'none' },
      });
    }
    await f.db.channelNotificationOverride.create({
      data: { userId: f.id.owner, channelId: other, level: 'all' },
    });
    const list = async (who: Who) =>
      (
        await f
          .http()
          .get('/api/notifications/channel-overrides')
          .set('Authorization', f.bearer(who))
          .expect(200)
      ).body as { channelId: string; level: string }[];

    expect(await list('member')).toEqual([
      expect.objectContaining({ channelId: general, level: 'none' }),
    ]);
    expect(await list('outsider')).toEqual([]);

    await f.db.membership.deleteMany({ where: { userId: f.id.member } });
    expect(await list('member')).toEqual([]);
  });
});
