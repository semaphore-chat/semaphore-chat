import { VoicePresenceService } from '@/voice-presence/voice-presence.service';
import { PushNotificationsService } from '@/push-notifications/push-notifications.service';
import { REDIS_CLIENT } from '@/redis/redis.constants';
import type Redis from 'ioredis';
import { authzFixture, AuthzFixture } from './helpers/authz-fixture';

// The real sender up to web-push: the payload, urgency and TTL are what
// would be encrypted and posted. Nothing leaves the test.
jest.mock('web-push', () => ({
  ...jest.requireActual<typeof import('web-push')>('web-push'),
  sendNotification: jest.fn(() => Promise.resolve({ statusCode: 201 })),
}));
import * as webpush from 'web-push';

const sendNotification = webpush.sendNotification as unknown as jest.Mock;

interface SentPush {
  endpoint: string;
  payload: {
    title: string;
    tag: string;
    data: Record<string, unknown>;
  };
  options: { urgency?: string; TTL?: number };
}

/**
 * Ringing a DM call by push when the app is closed: the server sends a
 * high-urgency, short-lived Web Push to the other members when a DM call
 * starts, and a cancel when it stops ringing for them. The ring's Decline
 * button posts a signed token bound to that one call, without a session.
 */
describe('DM call ring pushes (e2e)', () => {
  const names = ['owner', 'alice', 'bob', 'carol'] as const;
  type Who = (typeof names)[number];
  let f: AuthzFixture<Who>;
  let voice: VoicePresenceService;
  let pushService: PushNotificationsService;
  let bobAndAlice: string;
  let carolAndAlice: string;

  const redis = () => f.app.get<Redis>(REDIS_CLIENT);
  const endpointOf = (who: Who) => `https://push.example.com/e2e-${who}`;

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
  const sentTo = (who: Who, type: string) =>
    sent().filter(
      (push) =>
        push.endpoint === endpointOf(who) && push.payload.data.type === type,
    );

  /** Bounded poll: the push side runs on a fire-and-forget domain event. */
  async function waitFor(check: () => boolean): Promise<void> {
    for (let attempt = 0; attempt < 100; attempt++) {
      if (check()) return;
      await new Promise((resolve) => setTimeout(resolve, 20));
    }
    throw new Error('condition not met within 2 s');
  }

  const openDm = async (who: Who, other: Who) => {
    const dm = await f
      .http()
      .post('/api/direct-messages')
      .set('Authorization', f.bearer(who))
      .send({ userIds: [f.id[other]] })
      .expect(201);
    return (dm.body as { id: string }).id;
  };

  const decline = (token: unknown) =>
    f.http().post('/api/voice-presence/push/decline').send({ token });

  beforeAll(async () => {
    f = await authzFixture('dmpush', names);
    const c = await f.community();
    await f.join(c.id, 'alice', 'bob', 'carol');
    bobAndAlice = await openDm('alice', 'bob');
    carolAndAlice = await openDm('alice', 'carol');

    voice = f.app.get(VoicePresenceService);
    pushService = f.app.get(PushNotificationsService);
    expect(pushService.isEnabled()).toBe(true);

    for (const who of names) {
      await f.db.pushSubscription.create({
        data: {
          userId: f.id[who],
          endpoint: endpointOf(who),
          // Never used: sendNotification (which encrypts) is faked
          keys: { p256dh: 'e2e-p256dh', auth: 'e2e-auth' },
        },
      });
    }
  });

  afterAll(async () => {
    await f.app.close();
  });

  beforeEach(() => {
    sendNotification.mockClear();
  });

  it('rings the other member with a high-urgency, 30 s push, and not the caller', async () => {
    await voice.handleWebhookParticipantJoined(bobAndAlice, f.id.alice);
    await waitFor(() => sentTo('bob', 'DM_CALL_RING').length === 1);

    const [ring] = sentTo('bob', 'DM_CALL_RING');
    expect(ring.options).toMatchObject({ urgency: 'high', TTL: 30 });
    expect(ring.payload.tag).toBe(`dm-call:${bobAndAlice}`);
    expect(ring.payload.data).toMatchObject({
      v: 1,
      directMessageGroupId: bobAndAlice,
      callerId: f.id.alice,
      isGroup: false,
    });
    // Old native builds need a notificationId; without one they drop it
    expect(ring.payload.data).not.toHaveProperty('notificationId');
    expect(typeof ring.payload.data.declineToken).toBe('string');
    expect(sentTo('alice', 'DM_CALL_RING')).toHaveLength(0);
  });

  it('refuses a missing, forged or mark-read token, past no session', async () => {
    await decline('nope')
      .expect(401)
      .expect(({ body }: { body: { message: string } }) =>
        expect(body.message).toBe('Invalid or expired decline token'),
      );
    const markRead = pushService.createActionToken(f.id.bob, bobAndAlice);
    await decline(markRead).expect(401);
    await decline(undefined).expect(400);
  });

  it('declines with the ring token, without a session, and stops the ring', async () => {
    // End the first test's call; bob never answered it
    await voice.handleWebhookParticipantLeft(bobAndAlice, f.id.alice);
    await waitFor(() => sentTo('bob', 'DM_CALL_CANCEL').length === 1);
    expect(sentTo('bob', 'DM_CALL_CANCEL')[0].payload.data).toMatchObject({
      reason: 'ended',
    });
    sendNotification.mockClear();
    // A fresh call, past the per-DM ring cooldown
    await redis().del(`dm_call_push:cooldown:${bobAndAlice}`);
    await voice.handleWebhookParticipantJoined(bobAndAlice, f.id.alice);
    await waitFor(() => sentTo('bob', 'DM_CALL_RING').length === 1);
    const token = sentTo('bob', 'DM_CALL_RING')[0].payload.data.declineToken;

    await decline(token).expect(200);
    await waitFor(() => sentTo('bob', 'DM_CALL_CANCEL').length === 1);
    expect(sentTo('bob', 'DM_CALL_CANCEL')[0].payload.data).toMatchObject({
      reason: 'declined',
      startedAt: sentTo('bob', 'DM_CALL_RING')[0].payload.data.startedAt,
    });

    // Idempotent
    await decline(token).expect(200);

    // The call ends: bob declined, so no "missed call" for him
    sendNotification.mockClear();
    await voice.handleWebhookParticipantLeft(bobAndAlice, f.id.alice);
    // A later call in the same DM: the old token cannot decline it
    await voice.handleWebhookParticipantJoined(bobAndAlice, f.id.alice);
    await decline(token)
      .expect(401)
      .expect(({ body }: { body: { message: string } }) =>
        expect(body.message).toBe('That call is no longer ringing'),
      );
    await voice.handleWebhookParticipantLeft(bobAndAlice, f.id.alice);
    expect(sentTo('bob', 'DM_CALL_CANCEL')).toHaveLength(0);
  });

  it('sends "Missed call" when the call ends unanswered', async () => {
    await voice.handleWebhookParticipantJoined(carolAndAlice, f.id.alice);
    await waitFor(() => sentTo('carol', 'DM_CALL_RING').length === 1);

    await voice.handleWebhookParticipantLeft(carolAndAlice, f.id.alice);
    await waitFor(() => sentTo('carol', 'DM_CALL_CANCEL').length === 1);

    const [cancel] = sentTo('carol', 'DM_CALL_CANCEL');
    expect(cancel.payload.data).toMatchObject({
      reason: 'ended',
      v: 1,
      startedAt: sentTo('carol', 'DM_CALL_RING')[0].payload.data.startedAt,
    });
    expect(cancel.payload.title).toMatch(/^Missed call from /);
    expect(cancel.payload.tag).toBe(`dm-call:${carolAndAlice}`);
    expect(cancel.options).toMatchObject({ urgency: 'high', TTL: 86_400 });
  });

  it('a call that replaces one that never ended rings, without cancelling itself', async () => {
    await redis().del(`dm_call_push:cooldown:${carolAndAlice}`);
    await voice.handleWebhookParticipantJoined(carolAndAlice, f.id.alice);
    await waitFor(() => sentTo('carol', 'DM_CALL_RING').length === 1);
    // Alice's client dies and nothing says so; she calls again later
    const crash = async () => {
      await redis().del(
        `dm_voice_presence:user:${carolAndAlice}:${f.id.alice}`,
        `dm_call_push:cooldown:${carolAndAlice}`,
      );
      sendNotification.mockClear();
    };
    await crash();

    await voice.handleWebhookParticipantJoined(carolAndAlice, f.id.alice);
    await waitFor(() => sentTo('carol', 'DM_CALL_RING').length === 1);
    expect(sentTo('carol', 'DM_CALL_CANCEL')).toHaveLength(0);

    // The new ring doesn't reach carol: the old one must still stop
    await crash();
    await f.db.userNotificationSettings.upsert({
      where: { userId: f.id.carol },
      create: { userId: f.id.carol, dmNotifications: false },
      update: { dmNotifications: false },
    });
    await voice.handleWebhookParticipantJoined(carolAndAlice, f.id.alice);
    await waitFor(() => sentTo('carol', 'DM_CALL_CANCEL').length === 1);
    expect(sentTo('carol', 'DM_CALL_RING')).toHaveLength(0);
    expect(
      typeof sentTo('carol', 'DM_CALL_CANCEL')[0].payload.data.startedAt,
    ).toBe('number');

    await f.db.userNotificationSettings.update({
      where: { userId: f.id.carol },
      data: { dmNotifications: true },
    });
    await voice.handleWebhookParticipantLeft(carolAndAlice, f.id.alice);
  });

  it('does not ring a member who blocked the caller', async () => {
    await f.db.userBlock.create({
      data: { blockerId: f.id.carol, blockedId: f.id.alice },
    });
    await redis().del(`dm_call_push:cooldown:${carolAndAlice}`);

    await voice.handleWebhookParticipantJoined(carolAndAlice, f.id.alice);
    // The join has been fully handled once its call id exists; give the
    // push side a moment's worth of polling to (not) send anything
    expect(await voice.getDmCallId(carolAndAlice)).not.toBeNull();
    await expect(
      waitFor(() => sentTo('carol', 'DM_CALL_RING').length > 0),
    ).rejects.toThrow('condition not met');
    await voice.handleWebhookParticipantLeft(carolAndAlice, f.id.alice);
  });

  it('runs the mark-read push action without a session (the token is the auth)', async () => {
    await f
      .http()
      .post('/api/notifications/push/mark-read')
      .send({ token: 'nope' })
      .expect(401)
      .expect(({ body }: { body: { message: string } }) =>
        expect(body.message).toBe('Invalid or expired action token'),
      );

    const notification = await f.db.notification.create({
      data: {
        userId: f.id.bob,
        type: 'DIRECT_MESSAGE',
        directMessageGroupId: bobAndAlice,
        authorId: f.id.alice,
      },
    });
    const token = pushService.createActionToken(f.id.bob, notification.id);
    expect(typeof token).toBe('string');

    await f
      .http()
      .post('/api/notifications/push/mark-read')
      .send({ token })
      .expect(200)
      .expect({ success: true, message: 'Notification marked as read' });

    const updated = await f.db.notification.findUniqueOrThrow({
      where: { id: notification.id },
    });
    expect(updated.read).toBe(true);
  });
});
