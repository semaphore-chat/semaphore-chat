import { authzFixture, AuthzFixture } from './helpers/authz-fixture';

// The real sender up to web-push: the payload and TTL are what would be
// encrypted and posted. Nothing leaves the test.
jest.mock('web-push', () => ({
  ...jest.requireActual<typeof import('web-push')>('web-push'),
  sendNotification: jest.fn(() => Promise.resolve({ statusCode: 201 })),
}));
import * as webpush from 'web-push';

const sendNotification = webpush.sendNotification as unknown as jest.Mock;

interface SentPush {
  endpoint: string;
  payload: { title: string; tag: string; data: Record<string, unknown> };
  options: { urgency?: string; TTL?: number };
}

/**
 * Incoming friend requests by push: the receiver's closed app is told, and an
 * Android phone is told again when the request is withdrawn or answered.
 * The senders never connect a socket, so nobody counts as active.
 */
describe('Friend request pushes (e2e)', () => {
  const names = [
    'owner',
    'alice',
    'bob',
    'carol',
    'dave',
    'erin',
    'frank',
  ] as const;
  type Who = (typeof names)[number];
  let f: AuthzFixture<Who>;

  const endpointOf = (who: Who, device: 'web' | 'android') =>
    `https://push.example.com/e2e-friend-${who}-${device}`;

  const sent = (): SentPush[] =>
    sendNotification.mock.calls.map(
      ([subscription, body, options]: [
        { endpoint: string },
        string,
        SentPush['options'],
      ]) => ({
        endpoint: subscription.endpoint,
        payload: JSON.parse(body) as SentPush['payload'],
        options,
      }),
    );
  const sentTo = (who: Who, device: 'web' | 'android', type: string) =>
    sent().filter(
      (push) =>
        push.endpoint === endpointOf(who, device) &&
        push.payload.data.type === type,
    );

  /** Bounded poll: the push side runs on a fire-and-forget domain event. */
  async function waitFor(check: () => boolean): Promise<void> {
    for (let attempt = 0; attempt < 100; attempt++) {
      if (check()) return;
      await new Promise((resolve) => setTimeout(resolve, 20));
    }
    throw new Error('condition not met within 2 s');
  }

  const send = async (from: Who, to: Who) => {
    const response = await f
      .http()
      .post(`/api/friends/request/${f.id[to]}`)
      .set('Authorization', f.bearer(from))
      .expect(201);
    return (response.body as { id: string }).id;
  };
  const cancel = (who: Who, id: string) =>
    f
      .http()
      .delete(`/api/friends/cancel/${id}`)
      .set('Authorization', f.bearer(who))
      .expect(200);
  const alerted = (who: Who) =>
    waitFor(
      () =>
        sentTo(who, 'web', 'FRIEND_REQUEST').length === 1 &&
        sentTo(who, 'android', 'FRIEND_REQUEST').length === 1,
    );
  const withdrawn = (who: Who) =>
    waitFor(
      () => sentTo(who, 'android', 'FRIEND_REQUEST_WITHDRAWN').length >= 1,
    );
  const silent = () =>
    expect(waitFor(() => sent().length > 0)).rejects.toThrow(
      'condition not met',
    );

  beforeAll(async () => {
    f = await authzFixture('friendpush', names);
    for (const who of names) {
      for (const device of ['web', 'android'] as const) {
        await f.db.pushSubscription.create({
          data: {
            userId: f.id[who],
            endpoint: endpointOf(who, device),
            // Never used: sendNotification (which encrypts) is faked
            keys: { p256dh: 'e2e-p256dh', auth: 'e2e-auth' },
            userAgent:
              device === 'android'
                ? 'Semaphore-Android/1.0'
                : 'Mozilla/5.0 e2e',
          },
        });
      }
    }
  });

  afterAll(async () => {
    await f.app.close();
  });

  beforeEach(() => {
    sendNotification.mockClear();
  });

  it('pushes a new request to the receiver only, then withdraws it on cancel', async () => {
    const id = await send('alice', 'bob');
    await alerted('bob');

    const [push] = sentTo('bob', 'web', 'FRIEND_REQUEST');
    expect(push.options).toMatchObject({ urgency: 'normal', TTL: 86_400 });
    expect(push.payload.tag).toBe(`friend-request:${id}`);
    expect(push.payload.data).toMatchObject({
      v: 1,
      friendshipId: id,
      senderId: f.id.alice,
    });
    // Old native builds need a notificationId; without one they drop it
    expect(push.payload.data).not.toHaveProperty('notificationId');
    expect(sentTo('alice', 'web', 'FRIEND_REQUEST')).toHaveLength(0);

    sendNotification.mockClear();
    await cancel('alice', id);
    await withdrawn('bob');
    expect(sentTo('bob', 'web', 'FRIEND_REQUEST_WITHDRAWN')).toHaveLength(0);
  });

  it('does not alert again for a repeat within a day', async () => {
    sendNotification.mockClear();
    await send('alice', 'bob');
    await silent();
  });

  it('withdraws on accept, on decline and on a block', async () => {
    const accepted = await send('carol', 'bob');
    await alerted('bob');
    sendNotification.mockClear();
    await f
      .http()
      .post(`/api/friends/accept/${accepted}`)
      .set('Authorization', f.bearer('bob'))
      .expect(201);
    await withdrawn('bob');

    sendNotification.mockClear();
    const declined = await send('dave', 'bob');
    await alerted('bob');
    sendNotification.mockClear();
    await f
      .http()
      .delete(`/api/friends/decline/${declined}`)
      .set('Authorization', f.bearer('bob'))
      .expect(200);
    await withdrawn('bob');

    sendNotification.mockClear();
    await send('erin', 'bob');
    await alerted('bob');
    sendNotification.mockClear();
    await f
      .http()
      .post(`/api/users/block/${f.id.erin}`)
      .set('Authorization', f.bearer('bob'))
      .expect(201);
    await withdrawn('bob');
  });

  it('stays quiet when the receiver turned friend request alerts off', async () => {
    await f
      .http()
      .put('/api/notifications/settings')
      .set('Authorization', f.bearer('frank'))
      .send({ friendRequestNotifications: false })
      .expect(200)
      .expect(({ body }: { body: Record<string, unknown> }) =>
        expect(body.friendRequestNotifications).toBe(false),
      );

    await send('alice', 'frank');
    await silent();
  });

  it('keeps the switch off when an older client saves without it', async () => {
    await f
      .http()
      .put('/api/notifications/settings')
      .set('Authorization', f.bearer('frank'))
      .send({ doNotDisturb: false, desktopEnabled: true })
      .expect(200)
      .expect(({ body }: { body: Record<string, unknown> }) =>
        expect(body.friendRequestNotifications).toBe(false),
      );
  });

  it('alerts nobody for a sender the receiver blocked', async () => {
    await f
      .http()
      .post(`/api/users/block/${f.id.frank}`)
      .set('Authorization', f.bearer('dave'))
      .expect(201);
    await f
      .http()
      .post(`/api/friends/request/${f.id.dave}`)
      .set('Authorization', f.bearer('frank'))
      .expect(403);
    await silent();
  });

  it("withdraws the alert when the sender's account is deleted", async () => {
    const id = await send('carol', 'dave');
    await alerted('dave');
    sendNotification.mockClear();

    await f
      .http()
      .delete(`/api/users/admin/${f.id.carol}`)
      .set('Authorization', f.bearer('owner'))
      .expect(200);

    await withdrawn('dave');
    expect(
      sentTo('dave', 'android', 'FRIEND_REQUEST_WITHDRAWN')[0].payload.data,
    ).toMatchObject({ friendshipId: id });
  });
});
