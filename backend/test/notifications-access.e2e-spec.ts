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
  };
  const token: Record<keyof typeof users, string> = {} as never;
  const id: Record<keyof typeof users, string> = {} as never;
  let communityId: string;
  let channelId: string;
  let notificationId: string;

  const http = () => request(app.getHttpServer());
  const auth = (who: keyof typeof users) => `Bearer ${token[who]}`;

  const listIds = async () => {
    const res = await http()
      .get('/api/notifications')
      .set('Authorization', auth('member'))
      .expect(200);
    return (res.body as { notifications: { id: string }[] }).notifications.map(
      (n) => n.id,
    );
  };
  const unread = async () => {
    const res = await http()
      .get('/api/notifications/unread-count')
      .set('Authorization', auth('member'))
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
    await http()
      .post('/api/membership')
      .set('Authorization', auth('owner'))
      .send({ userId: id.member, communityId })
      .expect(201);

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
});
