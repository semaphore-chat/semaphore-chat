import * as request from 'supertest';
import { NotificationType } from '@prisma/client';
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
 * The notifications list follows channel access: once a reader is removed
 * from the community, their list and unread count drop the notification.
 */
describe('Notifications list follows channel access (e2e)', () => {
  let app: E2eApp;
  let db: DatabaseService;

  const users = {
    owner: { username: 'na-owner', password: 'Password123!' },
    member: { username: 'na-member', password: 'Password123!' },
    priv: { username: 'na-priv', password: 'Password123!' },
    dm: { username: 'na-dm', password: 'Password123!' },
  };
  const token: Record<keyof typeof users, string> = {} as never;
  const id: Record<keyof typeof users, string> = {} as never;
  let communityId: string;
  let channelId: string;
  let notificationId: string;
  let privateChannelId: string;
  let privateNotificationId: string;
  let groupId: string;
  let dmNotificationId: string;

  const http = () => request(app.getHttpServer());
  const auth = (who: keyof typeof users) => `Bearer ${token[who]}`;

  const listIds = async (who: keyof typeof users = 'member') => {
    const res = await http()
      .get('/api/notifications')
      .set('Authorization', auth(who))
      .expect(200);
    return (res.body as { notifications: { id: string }[] }).notifications.map(
      (n) => n.id,
    );
  };
  const unread = async (who: keyof typeof users = 'member') => {
    const res = await http()
      .get('/api/notifications/unread-count')
      .set('Authorization', auth(who))
      .expect(200);
    return (res.body as { count: number }).count;
  };

  beforeAll(async () => {
    app = await createE2eApp();
    db = app.get(DatabaseService);
    await resetDatabase(app);
    await seedInstanceInvite(app);
    for (const who of Object.keys(users) as (keyof typeof users)[]) {
      id[who] = (await registerUser(app, users[who])).id;
      token[who] = (
        await loginUser(app, users[who].username, users[who].password)
      ).accessToken;
    }

    const community = await http()
      .post('/api/community')
      .set('Authorization', auth('owner'))
      .send({ name: 'Notif access', description: 'e2e' })
      .expect(201);
    communityId = (community.body as { id: string }).id;
    for (const who of ['member', 'priv', 'dm'] as const) {
      await http()
        .post('/api/membership')
        .set('Authorization', auth('owner'))
        .send({ userId: id[who], communityId })
        .expect(201);
    }

    const channel = await http()
      .post('/api/channels')
      .set('Authorization', auth('owner'))
      .send({ name: 'general2', communityId, type: 'TEXT', isPrivate: false })
      .expect(201);
    channelId = (channel.body as { id: string }).id;

    const message = await http()
      .post('/api/messages')
      .set('Authorization', auth('owner'))
      .send({
        channelId,
        spans: [
          {
            type: 'PLAINTEXT',
            text: 'hello there',
            userId: null,
            specialKind: null,
            communityId: null,
            aliasId: null,
          },
        ],
        attachments: [],
      })
      .expect(201);
    const notification = await db.notification.create({
      data: {
        userId: id.member,
        type: NotificationType.USER_MENTION,
        messageId: (message.body as { id: string }).id,
        channelId,
        authorId: id.owner,
      },
    });
    notificationId = notification.id;

    // A private channel the reader belongs to
    const privateChannel = await db.channel.create({
      data: { name: 'secret', communityId, type: 'TEXT', isPrivate: true },
    });
    privateChannelId = privateChannel.id;
    await db.channelMembership.create({
      data: { userId: id.priv, channelId: privateChannelId },
    });
    privateNotificationId = (
      await db.notification.create({
        data: {
          userId: id.priv,
          type: NotificationType.USER_MENTION,
          channelId: privateChannelId,
          authorId: id.owner,
        },
      })
    ).id;

    // A group DM the reader belongs to
    const dmGroup = await http()
      .post('/api/direct-messages')
      .set('Authorization', auth('owner'))
      .send({ userIds: [id.dm, id.member] })
      .expect(201);
    groupId = (dmGroup.body as { id: string }).id;
    dmNotificationId = (
      await db.notification.create({
        data: {
          userId: id.dm,
          type: NotificationType.DIRECT_MESSAGE,
          directMessageGroupId: groupId,
          authorId: id.owner,
        },
      })
    ).id;
  });

  afterAll(async () => {
    await app.close();
  });

  it('lists the notification and counts it unread while the reader is a member', async () => {
    expect(await listIds()).toContain(notificationId);
    expect(await unread()).toBe(1);
  });

  it('drops it from the list and the unread count after removal from the community', async () => {
    await http()
      .delete(`/api/membership/community/${communityId}/user/${id.member}`)
      .set('Authorization', auth('owner'))
      .expect(204);

    expect(await listIds()).not.toContain(notificationId);
    expect(await unread()).toBe(0);
    await http()
      .post(`/api/notifications/${notificationId}/read`)
      .set('Authorization', auth('member'))
      .expect(404);
  });

  it('drops a private-channel notification after removal from the channel', async () => {
    expect(await listIds('priv')).toContain(privateNotificationId);
    expect(await unread('priv')).toBe(1);

    await http()
      .delete(
        `/api/channel-membership/channel/${privateChannelId}/user/${id.priv}`,
      )
      .set('Authorization', auth('owner'))
      .expect(204);

    expect(await listIds('priv')).not.toContain(privateNotificationId);
    expect(await unread('priv')).toBe(0);
  });

  it('drops a group DM notification after leaving the group', async () => {
    expect(await listIds('dm')).toContain(dmNotificationId);
    expect(await unread('dm')).toBe(1);

    await http()
      .delete(`/api/direct-messages/${groupId}/members/me`)
      .set('Authorization', auth('dm'))
      .expect(204);

    expect(await listIds('dm')).not.toContain(dmNotificationId);
    expect(await unread('dm')).toBe(0);
  });
});
