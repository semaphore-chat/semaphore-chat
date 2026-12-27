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

  it('says nothing about a browser that signed out and back in', async () => {
    const browser = randomUUID();
    await signedIn('alice', randomUUID());
    const res = await signedIn('alice', browser);
    const cookie = extractCookie(getSetCookies(res), 'refresh_token')!;
    await request(server())
      .post('/api/auth/logout')
      .set(
        'Authorization',
        `Bearer ${(res.body as { accessToken: string }).accessToken}`,
      )
      .set('Cookie', cookie)
      .expect(201);
    told.mockClear();

    await signedIn('alice', browser);

    expect(notices()).toHaveLength(0);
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
