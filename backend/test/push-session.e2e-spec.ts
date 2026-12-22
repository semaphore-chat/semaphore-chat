import * as request from 'supertest';
import { createHash, randomBytes, randomUUID } from 'crypto';
import { promises as dnsPromises } from 'dns';
import {
  createE2eApp,
  resetDatabase,
  seedInstanceInvite,
  extractCookie,
  getSetCookies,
  E2eApp,
  E2E_INVITE_CODE,
} from './helpers/e2e-app';
import {
  AuthAttemptLimiter,
  LOGIN_FAILURE_LIMIT,
} from '@/auth/auth-attempt-limiter.service';
import { AuthService } from '@/auth/auth.service';
import { DatabaseService } from '@/database/database.service';

jest.mock('web-push', () => ({
  ...jest.requireActual<typeof import('web-push')>('web-push'),
  sendNotification: jest.fn(() => Promise.resolve({ statusCode: 201 })),
}));
import * as webpush from 'web-push';

const sendNotification = webpush.sendNotification as unknown as jest.Mock;

/** A push subscription belongs to the session that made it, and ends with it. */
describe('Push subscriptions and sessions (e2e)', () => {
  let app: E2eApp;
  let db: DatabaseService;

  const creds = {
    username: 'e2e-push-session',
    password: 'Password123!',
    email: 'e2e-push-session@test.local',
  };
  const http = () => request(app.getHttpServer());

  interface Session {
    accessToken: string;
    refreshCookie: string;
    sessionId: string;
    deviceId: string;
    endpoint: string;
  }

  const sidOf = (token: string) =>
    (
      JSON.parse(Buffer.from(token.split('.')[1], 'base64url').toString()) as {
        sid: string;
      }
    ).sid;

  async function signIn(deviceId: string = randomUUID()) {
    const res = await http()
      .post('/api/auth/login')
      .set('User-Agent', 'e2e-browser')
      .set('X-Device-Id', deviceId)
      .send({ username: creds.username, password: creds.password })
      .expect(200);
    const { accessToken } = res.body as { accessToken: string };
    return {
      accessToken,
      refreshCookie: extractCookie(getSetCookies(res), 'refresh_token')!,
      sessionId: sidOf(accessToken),
      deviceId,
    };
  }

  const subscribe = (accessToken: string, endpoint: string) =>
    http()
      .post('/api/push/subscribe')
      .set('Authorization', `Bearer ${accessToken}`)
      .send({ endpoint, keys: { p256dh: 'p256dh-key', auth: 'auth-key' } })
      .expect(201);

  async function device(deviceId?: string): Promise<Session> {
    const session = await signIn(deviceId);
    const endpoint = `https://fcm.googleapis.com/fcm/send/${randomUUID()}`;
    await subscribe(session.accessToken, endpoint);
    return { ...session, endpoint };
  }

  const endpoints = async () =>
    (await db.pushSubscription.findMany()).map((s) => s.endpoint).sort();

  const refresh = (cookie: string, userAgent = 'e2e-browser') =>
    http()
      .post('/api/auth/refresh')
      .set('User-Agent', userAgent)
      .set('Cookie', cookie);

  beforeAll(async () => {
    app = await createE2eApp();
    db = app.get(DatabaseService);
    await resetDatabase(app);
    await seedInstanceInvite(app);
    await http()
      .post('/api/users')
      .send({ code: E2E_INVITE_CODE, ...creds })
      .expect(201);
  });

  afterAll(async () => {
    await app.close();
  });

  beforeEach(async () => {
    jest
      .spyOn(dnsPromises, 'lookup')
      .mockImplementation((() =>
        Promise.resolve([{ address: '142.250.0.1', family: 4 }])) as never);
    await db.pushSubscription.deleteMany();
    sendNotification.mockClear();
  });

  it('revoking a session ends its subscription and no other', async () => {
    const s1 = await device();
    const s2 = await device();

    await http()
      .delete(`/api/auth/sessions/${s1.sessionId}`)
      .set('Authorization', `Bearer ${s2.accessToken}`)
      .expect(200);

    expect(await endpoints()).toEqual([s2.endpoint]);
    // What every push (messages, call rings) is sent to
    await http()
      .post('/api/push/test')
      .set('Authorization', `Bearer ${s2.accessToken}`)
      .expect(200);
    expect(
      sendNotification.mock.calls.map(
        ([s]: [{ endpoint: string }]) => s.endpoint,
      ),
    ).toEqual([s2.endpoint]);
  });

  it('a token rotation keeps the subscription, and the rotated session still ends it', async () => {
    const s1 = await device();
    const res = await refresh(s1.refreshCookie).expect(200);
    const rotated = (res.body as { accessToken: string }).accessToken;

    expect(sidOf(rotated)).toBe(s1.sessionId);
    expect(await endpoints()).toEqual([s1.endpoint]);

    await http()
      .delete(`/api/auth/sessions/${s1.sessionId}`)
      .set('Authorization', `Bearer ${rotated}`)
      .expect(200);
    expect(await endpoints()).toEqual([]);
  });

  it('logout ends this session’s subscription', async () => {
    const s1 = await device();
    const s2 = await device();

    await http()
      .post('/api/auth/logout')
      .set('Authorization', `Bearer ${s1.accessToken}`)
      .set('Cookie', s1.refreshCookie)
      .expect(201);

    expect(await endpoints()).toEqual([s2.endpoint]);
  });

  it('a reused refresh token ends the subscription with the session', async () => {
    const s1 = await device();
    const s2 = await device();
    await refresh(s1.refreshCookie).expect(200);

    await refresh(s1.refreshCookie, 'another-client').expect(401);

    expect(await endpoints()).toEqual([s2.endpoint]);
  });

  it('signing in again on the same device ends the replaced session’s subscription', async () => {
    const s1 = await device();
    const s2 = await device();

    await signIn(s1.deviceId);

    expect(await endpoints()).toEqual([s2.endpoint]);
  });

  it('the token clean-up ends the subscriptions of expired sessions', async () => {
    const s1 = await device();
    const s2 = await device();
    await db.refreshToken.updateMany({
      where: { familyId: s1.sessionId },
      data: { expiresAt: new Date(Date.now() - 1000) },
    });

    await app.get(AuthService).cleanExpiredTokens();

    expect(await endpoints()).toEqual([s2.endpoint]);
  });

  it('a subscription without a session stays until it is subscribed again', async () => {
    const s1 = await device();
    await db.pushSubscription.updateMany({ data: { sessionId: null } });
    await app.get(AuthService).cleanExpiredTokens();
    expect(await endpoints()).toEqual([s1.endpoint]);

    await subscribe(s1.accessToken, s1.endpoint);

    const [row] = await db.pushSubscription.findMany();
    expect(row.sessionId).toBe(s1.sessionId);
  });

  it('limits wrong passwords when approving a browser sign-in', async () => {
    const limiter = app.get<AuthAttemptLimiter>(
      AuthAttemptLimiter,
    ) as unknown as {
      enabled: boolean;
    };
    const session = await signIn();
    const approve = (password: string) =>
      http()
        .post('/api/auth/desktop/authorize')
        .set('Authorization', `Bearer ${session.accessToken}`)
        .send({
          codeChallenge: createHash('sha256')
            .update(randomBytes(32))
            .digest('base64url'),
          codeChallengeMethod: 'S256',
          password,
        });

    limiter.enabled = true;
    try {
      for (let i = 0; i < LOGIN_FAILURE_LIMIT - 1; i++) {
        await approve('wrong-password').expect(403);
      }
      // A success clears the count
      await approve(creds.password).expect(200);
      for (let i = 0; i < LOGIN_FAILURE_LIMIT; i++) {
        await approve('wrong-password').expect(403);
      }
      await approve(creds.password).expect(429);
    } finally {
      limiter.enabled = false;
    }
  });
});
