import * as request from 'supertest';
import { randomUUID } from 'crypto';
import type Redis from 'ioredis';
import { ConfigService } from '@nestjs/config';
import { EventEmitter2 } from '@nestjs/event-emitter';
import { ServerEvents } from '@semaphore-chat/shared';
import {
  createE2eApp,
  E2eApp,
  extractCookie,
  getSetCookies,
  registerUser,
  resetDatabase,
  seedInstanceInvite,
} from './helpers/e2e-app';
import { AuthAttemptLimiter } from '@/auth/auth-attempt-limiter.service';
import { DatabaseService } from '@/database/database.service';
import { REDIS_CLIENT } from '@/redis/redis.constants';
import { WebsocketService } from '@/websocket/websocket.service';

/**
 * The "signed in on another device" notice for password sign-ins, and the
 * limit on password tries, against real Postgres + Redis. The attempt
 * counters are off under NODE_ENV=test, so this app gets them on.
 */
describe('Password sign-in notice and limit (e2e)', () => {
  let app: E2eApp;
  let redis: Redis;
  let told: jest.SpyInstance;

  const password = 'Password123!';
  const server = () => app.getHttpServer();

  const signIn = (username: string, deviceId?: string, pass = password) => {
    const req = request(server()).post('/api/auth/login');
    if (deviceId) req.set('X-Device-Id', deviceId);
    return req.send({ username, password: pass });
  };
  const signedIn = async (username: string, deviceId?: string) =>
    signIn(username, deviceId).expect(200);
  type SignIn = Awaited<ReturnType<typeof signedIn>>;
  const bearer = (res: SignIn) =>
    `Bearer ${(res.body as { accessToken: string }).accessToken}`;
  const signOut = (res: SignIn) =>
    request(server())
      .post('/api/auth/logout')
      .set('Authorization', bearer(res))
      .set('Cookie', extractCookie(getSetCookies(res), 'refresh_token')!)
      .expect(201);
  /** As if the device's session had begun `hours` ago. */
  const backdate = (deviceId: string, hours = 25) =>
    app.get(DatabaseService).refreshToken.updateMany({
      where: { deviceId },
      data: { createdAt: new Date(Date.now() - hours * 60 * 60 * 1000) },
    });
  /** Sign in, stay for a day, sign out: the account knows the device. */
  const leaveBehind = async (deviceId: string) => {
    const res = await signedIn('alice', deviceId);
    await backdate(deviceId);
    await signOut(res);
  };
  /** How many notices a sign-in from the device raises. */
  const noticesFor = async (deviceId: string) => {
    told.mockClear();
    await signedIn('alice', deviceId);
    return notices().length;
  };

  const notices = () =>
    (told.mock.calls as unknown[][]).filter(
      (call) => call[2] === ServerEvents.DESKTOP_SIGN_IN,
    );

  beforeAll(async () => {
    app = await createE2eApp({
      overrides: (builder) =>
        builder.overrideProvider(AuthAttemptLimiter).useFactory({
          factory: (client: Redis) =>
            new AuthAttemptLimiter(client, {
              get: () => 'production',
            } as unknown as ConfigService),
          inject: [REDIS_CLIENT],
        }),
    });
    redis = app.get<Redis>(REDIS_CLIENT);
  });

  afterAll(async () => {
    await app.close();
  });

  beforeEach(async () => {
    jest.restoreAllMocks();
    await resetDatabase(app);
    await redis.flushdb();
    await seedInstanceInvite(app);
    await registerUser(app, { username: 'alice', password });
    told = jest.spyOn(app.get(WebsocketService), 'sendToRoomExcept');
  });

  it('says nothing about the first sign-in', async () => {
    await signedIn('alice', randomUUID());

    expect(notices()).toHaveLength(0);
  });

  it('tells the other sessions about a new device, not the new one', async () => {
    await signedIn('alice', randomUUID());

    const res = await signedIn('alice', randomUUID());

    const { accessToken } = res.body as { accessToken: string };
    const { sid } = JSON.parse(
      Buffer.from(accessToken.split('.')[1], 'base64url').toString(),
    ) as { sid: string };
    expect(notices()).toEqual([
      [
        expect.stringMatching(/^user:/),
        expect.stringContaining(sid),
        ServerEvents.DESKTOP_SIGN_IN,
        expect.objectContaining({ signedInAt: expect.any(String) as string }),
      ],
    ]);
  });

  it('says nothing about a device that has a session', async () => {
    const known = randomUUID();
    await signedIn('alice', known);

    await signedIn('alice', known);

    expect(notices()).toHaveLength(0);
  });

  it('says nothing about a day-old session that signed out and back in', async () => {
    const browser = randomUUID();
    await signedIn('alice', randomUUID());
    await leaveBehind(browser);

    expect(await noticesFor(browser)).toBe(0);
  });

  it('tells again about a device that signed out within a day', async () => {
    const browser = randomUUID();
    await signedIn('alice', randomUUID());
    const res = await signedIn('alice', browser);
    await backdate(browser, 23);
    await signOut(res);

    expect(await noticesFor(browser)).toBe(1);
  });

  it('counts a session’s age from before its refreshes', async () => {
    const browser = randomUUID();
    await signedIn('alice', randomUUID());
    const res = await signedIn('alice', browser);
    await backdate(browser);
    const refreshed = await request(server())
      .post('/api/auth/refresh')
      .set('Cookie', extractCookie(getSetCookies(res), 'refresh_token')!)
      .expect(201);
    await signOut(refreshed as unknown as SignIn);

    expect(await noticesFor(browser)).toBe(0);
  });

  it('tells again after the other sessions were all ended', async () => {
    const browser = randomUUID();
    const owner = await signedIn('alice', randomUUID());
    await leaveBehind(browser);

    await request(server())
      .delete('/api/auth/sessions')
      .set('Authorization', bearer(owner))
      .set('Cookie', extractCookie(getSetCookies(owner), 'refresh_token')!)
      .expect(200);

    expect(await noticesFor(browser)).toBe(1);
  });

  it('tells again after that device’s session was ended', async () => {
    const browser = randomUUID();
    const kept = randomUUID();
    const owner = await signedIn('alice', randomUUID());
    await leaveBehind(browser);
    await leaveBehind(kept);
    await signedIn('alice', browser);
    const row = await app
      .get(DatabaseService)
      .refreshToken.findFirstOrThrow({ where: { deviceId: browser } });

    await request(server())
      .delete(`/api/auth/sessions/${row.familyId}`)
      .set('Authorization', bearer(owner))
      .expect(200);

    expect(await noticesFor(browser)).toBe(1);
    expect(await noticesFor(kept)).toBe(0);
  });

  it('knows a device of its own account only', async () => {
    const browser = randomUUID();
    await registerUser(app, { username: 'bob', password });
    await signedIn('bob', browser);
    await signedIn('alice', randomUUID());

    expect(await noticesFor(browser)).toBe(1);
  });

  it('says nothing when the account’s only session has expired', async () => {
    await signedIn('alice', randomUUID());
    await app.get(DatabaseService).refreshToken.updateMany({
      data: { expiresAt: new Date(Date.now() - 1000) },
    });

    expect(await noticesFor(randomUUID())).toBe(0);
  });

  it('signs in when the notice cannot be raised', async () => {
    await signedIn('alice', randomUUID());
    const emitter = app.get(EventEmitter2);
    const emit = jest.spyOn(emitter, 'emit').mockImplementation(() => {
      throw new Error('no');
    });

    const res = await signedIn('alice', randomUUID());

    expect(emit).toHaveBeenCalled();
    expect((res.body as { accessToken: string }).accessToken).toBeTruthy();
  });

  it('checks no more than ten passwords sent at once', async () => {
    const results = await Promise.all(
      Array.from({ length: 15 }, () => signIn('alice', undefined, 'wrong')),
    );

    expect(results.filter((r) => r.status === 401)).toHaveLength(10);
    expect(results.filter((r) => r.status === 429)).toHaveLength(5);
    await signIn('alice').expect(429);
  });

  it('clears the count with a right password', async () => {
    for (let round = 0; round < 2; round++) {
      for (let i = 0; i < 9; i++) {
        await signIn('alice', undefined, 'wrong').expect(401);
      }
      await signedIn('alice');
    }
  });
});
