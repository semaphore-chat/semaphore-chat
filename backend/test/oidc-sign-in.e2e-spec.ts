import { randomUUID } from 'crypto';
import { createHash } from 'crypto';
import * as request from 'supertest';
import type Redis from 'ioredis';
import { ErrorCode, ServerEvents } from '@semaphore-chat/shared';
import {
  CapturingLogger,
  createE2eApp,
  E2E_INVITE_CODE,
  E2eApp,
  getSetCookies,
  loginUser,
  registerUser,
  resetDatabase,
  seedInstanceInvite,
} from './helpers/e2e-app';
import { FakeOidcProvider } from './helpers/fake-oidc-provider';
import { AuthAttemptLimiter } from '@/auth/auth-attempt-limiter.service';
import { AuthService } from '@/auth/auth.service';
import { DatabaseService } from '@/database/database.service';
import { OidcSettingsService } from '@/oidc/oidc-settings.service';
import { REDIS_CLIENT } from '@/redis/redis.constants';
import { run } from '@/scripts/semaphore-admin';
import { WebsocketService } from '@/websocket/websocket.service';
import { UserService } from '@/user/user.service';

interface Body {
  status?: string;
  url?: string;
  flow?: string;
  accessToken?: string;
  refreshToken?: string;
  errorCode?: string;
  message?: string;
  canCreate?: boolean;
  suggestedUsername?: string;
  label?: string;
  emailInUse?: boolean;
  id?: string;
}

/** One browser's attempt: its id, its cookie and where the provider sends it. */
interface Attempt {
  flow: string;
  cookie: string;
  setCookie: string;
  url: URL;
  callback: URL;
}

/**
 * Signing in with the provider (#287), against real Postgres + Redis and a fake
 * provider in this process.
 */
describe('OIDC sign-in (e2e)', () => {
  let app: E2eApp;
  let db: DatabaseService;
  let redis: Redis;
  let fake: FakeOidcProvider;
  let ownerToken: string;
  let ownerId: string;
  let aliceId: string;

  const logger = new CapturingLogger();
  const environment = { ...process.env };
  const password = 'Password123!';
  const publicUrl = 'https://chat.test';

  const post = async (
    path: string,
    body: object,
    cookie?: string,
    headers: Record<string, string> = {},
  ): Promise<{ status: number; body: Body; cookies: string[] }> => {
    const req = request(app.getHttpServer()).post(`/api/${path}`);
    req.set(headers);
    if (cookie) req.set('Cookie', cookie);
    const res = await req.send(body);
    return {
      status: res.status,
      body: res.body as Body,
      cookies: getSetCookies(res),
    };
  };

  /** `start`, then the person signs in at the provider. */
  const begin = async (body: object = {}): Promise<Attempt> => {
    const res = await post('auth/oidc/start', body);
    expect(res.status).toBe(200);
    const flow = res.body.flow!;
    const setCookie = res.cookies.find((c) => c.includes('oidc-'))!;
    return {
      flow,
      setCookie,
      cookie: setCookie.split(';')[0],
      url: new URL(res.body.url!),
      callback: fake.authorize(res.body.url!),
    };
  };

  /** The provider's redirect arriving. */
  const arrive = async (callback: URL, cookie?: string) => {
    const req = request(app.getHttpServer()).get(
      `${callback.pathname}${callback.search}`,
    );
    if (cookie) req.set('Cookie', cookie);
    const res = await req.expect(302);
    const location = new URL(res.headers.location);
    const [route, search] = location.hash.split('?');
    return {
      headers: res.headers,
      origin: location.origin,
      route,
      query: new URLSearchParams(search),
    };
  };

  /** Through to the web app's page. */
  const signInAtProvider = async (body: object = {}) => {
    const attempt = await begin(body);
    const page = await arrive(attempt.callback, attempt.cookie);
    expect(page.query.get('error')).toBeNull();
    return attempt;
  };

  const resolve = (a: Attempt) =>
    post('auth/oidc/resolve', { flow: a.flow }, a.cookie);
  const create = (a: Attempt, username: string, inviteCode?: string) =>
    post('auth/oidc/create', { flow: a.flow, username, inviteCode }, a.cookie);
  const linkExisting = (a: Attempt, username: string, pass = password) =>
    post(
      'auth/oidc/link-existing',
      { flow: a.flow, username, password: pass },
      a.cookie,
    );
  /** As far as the "create or link" page. */
  const atAccountPage = async () => {
    const attempt = await signInAtProvider();
    const res = await resolve(attempt);
    expect(res.body.status).toBe('newAccount');
    return attempt;
  };

  const person = (sub: string, claims: object = {}) => {
    fake.claims = {
      sub,
      email: `${sub}@provider.test`,
      name: `Name of ${sub}`,
      preferred_username: sub,
      ...claims,
    };
  };
  const linkTo = (userId: string, subject: string) =>
    db.userIdentity.create({
      data: { userId, issuer: fake.issuer, subject },
    });
  const settings = (data: object) =>
    db.oidcSettings.update({ where: { id: 1 }, data });
  const changeSettings = () => settings({ revision: { increment: 1 } });
  const identities = (userId: string) =>
    db.userIdentity.findMany({ where: { userId } });
  const sessions = (userId: string) =>
    db.refreshToken.count({ where: { userId } });
  const userNamed = (username: string) =>
    db.user.findUnique({ where: { username } });

  beforeAll(async () => {
    process.env.OIDC_ALLOW_INSECURE_HTTP = 'true';
    delete process.env.PUBLIC_APP_URL;
    fake = await FakeOidcProvider.start();
    app = await createE2eApp({ logger });
    db = app.get(DatabaseService);
    redis = app.get<Redis>(REDIS_CLIENT);
  });

  afterAll(async () => {
    process.env = environment;
    await app.close();
    await fake.stop();
  });

  beforeEach(async () => {
    jest.restoreAllMocks();
    fake.reset();
    logger.clear();
    await resetDatabase(app);
    await seedInstanceInvite(app);
    ownerId = (await registerUser(app, { username: 'owner', password })).id;
    aliceId = (
      await registerUser(app, {
        username: 'alice',
        password,
        email: 'Alice@Example.com',
      })
    ).id;
    ownerToken = (await loginUser(app, 'owner', password)).accessToken;
    await request(app.getHttpServer())
      .patch('/api/instance/oidc')
      .set('Authorization', `Bearer ${ownerToken}`)
      .send({
        enabled: true,
        issuerUrl: fake.issuer,
        clientId: fake.clientId,
        clientSecret: fake.clientSecret,
        publicUrl,
      })
      .expect(200);
    fake.reset();
    person('newcomer');
  });

  describe('the "signed in on another device" notice', () => {
    const watch = () => {
      const websockets = app.get(WebsocketService);
      const all = jest.spyOn(websockets, 'sendToRoom');
      const others = jest.spyOn(websockets, 'sendToRoomExcept');
      return () =>
        [
          ...all.mock.calls.map((call) => call[1]),
          ...others.mock.calls.map((call) => call[2]),
        ].filter((event) => event === ServerEvents.DESKTOP_SIGN_IN);
    };

    it('tells about a provider sign-in of an account signed in elsewhere', async () => {
      await loginUser(app, 'alice', password);
      await linkTo(aliceId, 'newcomer');
      const notices = watch();

      const res = await resolve(await signInAtProvider());

      expect(res.body.status).toBe('signedIn');
      expect(notices()).toHaveLength(1);
    });

    it('says nothing when the same device signs in at the provider again', async () => {
      await loginUser(app, 'alice', password);
      await linkTo(aliceId, 'newcomer');
      const device = randomUUID();
      const notices = watch();

      for (let round = 0; round < 2; round++) {
        const attempt = await signInAtProvider();
        const res = await post(
          'auth/oidc/resolve',
          { flow: attempt.flow },
          attempt.cookie,
          { 'X-Device-Id': device },
        );
        expect(res.body.status).toBe('signedIn');
      }

      expect(notices()).toHaveLength(1);
    });

    it('says nothing about an account’s first session', async () => {
      const notices = watch();

      const made = await create(await atAccountPage(), 'Newcomer');

      expect(made.status).toBe(200);
      expect(notices()).toHaveLength(0);
    });

    it('tells once about a link made with a password', async () => {
      await loginUser(app, 'alice', password);
      const attempt = await atAccountPage();
      const notices = watch();
      const sent = jest.spyOn(app.get(WebsocketService), 'sendToRoom');

      expect((await linkExisting(attempt, 'alice')).status).toBe(200);

      expect(notices()).toHaveLength(1);
      expect(sent.mock.calls.map((call) => call[2])).toContainEqual(
        expect.objectContaining({ kind: 'link' }),
      );
    });
  });

  describe('the web flow', () => {
    it('makes an account on the first sign-in and signs in on the next', async () => {
      const first = await begin();
      expect(first.url.searchParams.get('prompt')).toBeNull();
      expect(first.url.searchParams.get('redirect_uri')).toBe(
        `${publicUrl}/api/auth/oidc/callback`,
      );
      expect(first.setCookie).toMatch(/^__Host-oidc-/);
      for (const part of ['HttpOnly', 'Secure', 'SameSite=Lax', 'Path=/']) {
        expect(first.setCookie).toContain(part);
      }
      const keys = await redis.keys('auth:oidc-flow:*');
      const ttl = await redis.ttl(`auth:oidc-flow:${first.flow}`);
      expect(keys).toContain(`auth:oidc-flow:${first.flow}`);
      expect(ttl).toBeGreaterThan(500);
      expect(ttl).toBeLessThanOrEqual(600);

      const page = await arrive(first.callback, first.cookie);
      expect(page).toMatchObject({ origin: publicUrl, route: '#/oidc' });
      expect([...page.query]).toEqual([['flow', first.flow]]);
      expect(page.headers['cache-control']).toBe('no-store');
      expect(page.headers['referrer-policy']).toBe('no-referrer');
      // The callback signs nobody in
      expect(page.headers['set-cookie']).toBeUndefined();

      const offer = await resolve(first);
      expect(offer.body).toEqual({
        status: 'newAccount',
        canCreate: true,
        suggestedUsername: 'newcomer',
        label: 'newcomer@provider.test',
        emailInUse: false,
      });

      const made = await create(first, 'Newcomer');
      expect(made.status).toBe(200);
      expect(made.body.accessToken).toBeTruthy();
      expect(made.body.refreshToken).toBeUndefined();
      expect(made.cookies.join()).toContain('refresh_token=');
      // The attempt's cookie goes
      expect(made.cookies.join()).toMatch(/__Host-oidc-[^=]+=;/);

      const user = (await userNamed('newcomer'))!;
      expect(user).toMatchObject({
        hashedPassword: null,
        role: 'USER',
        email: 'newcomer@provider.test',
        displayName: 'Name of newcomer',
      });
      await expect(
        db.userAppearanceSettings.findUnique({ where: { userId: user.id } }),
      ).resolves.toMatchObject({
        darkTheme: 'blue-hour',
        lightTheme: 'fresh-paint',
      });
      await expect(identities(user.id)).resolves.toMatchObject([
        { issuer: fake.issuer, subject: 'newcomer' },
      ]);
      await request(app.getHttpServer())
        .get('/api/users/profile')
        .set('Authorization', `Bearer ${made.body.accessToken}`)
        .expect(200);

      const again = await signInAtProvider();
      const signedIn = await resolve(again);
      expect(signedIn.body.status).toBe('signedIn');
      expect(signedIn.body.accessToken).toBeTruthy();
      expect(signedIn.cookies.join()).toContain('refresh_token=');
    });

    it('answers each step once', async () => {
      await linkTo(aliceId, 'newcomer');
      const attempt = await begin();
      await arrive(attempt.callback, attempt.cookie);

      const replay = await arrive(attempt.callback, attempt.cookie);
      expect(replay.query.get('error')).toBe(ErrorCode.OIDC_FLOW_EXPIRED);
      expect(fake.requests.filter((r) => r === 'POST /token')).toHaveLength(1);

      const before = await sessions(aliceId);
      const both = await Promise.all([resolve(attempt), resolve(attempt)]);
      expect(both.map((r) => r.status).sort()).toEqual([200, 400]);
      const later = await resolve(attempt);
      expect(later.body.errorCode).toBe(ErrorCode.OIDC_FLOW_EXPIRED);
      expect(later.body.accessToken).toBeUndefined();
      await expect(sessions(aliceId)).resolves.toBe(before + 1);

      // Nor can a finished attempt make or link anything
      expect((await create(attempt, 'another')).status).toBe(400);
      expect((await linkExisting(attempt, 'owner')).status).toBe(400);
    });

    it('offers the account page once, and makes one account', async () => {
      const attempt = await atAccountPage();
      expect((await resolve(attempt)).body.errorCode).toBe(
        ErrorCode.OIDC_FLOW_EXPIRED,
      );
      const both = await Promise.all([
        create(attempt, 'first-name'),
        create(attempt, 'second-name'),
      ]);
      expect(both.map((r) => r.status).sort()).toEqual([200, 400]);
      await expect(db.user.count()).resolves.toBe(3);
    });

    it('makes the app sign in at the provider again, and remembers it', async () => {
      const codeChallenge = createHash('sha256')
        .update('v')
        .digest('base64url');
      await linkTo(aliceId, 'newcomer');
      const attempt = await signInAtProvider({ codeChallenge });
      expect(attempt.url.searchParams.get('prompt')).toBe('login');
      await resolve(attempt);

      const kept = JSON.parse(
        (await redis.get(`auth:oidc-flow:${attempt.flow}`))!,
      ) as Record<string, unknown>;
      expect(kept).toMatchObject({
        status: 'done',
        purpose: 'signIn',
        userId: aliceId,
        codeChallenge,
      });
      expect(kept.sessionId).toEqual(expect.any(String));
    });

    it('is off without a provider', async () => {
      await settings({ enabled: false });
      const res = await post('auth/oidc/start', {});
      expect(res.status).toBe(403);
      expect(res.body.errorCode).toBe(ErrorCode.OIDC_OFF);
    });

    it('answers 503 when Redis fails, and passwords still work', async () => {
      jest.spyOn(redis, 'set').mockRejectedValueOnce(new Error('down'));
      expect((await post('auth/oidc/start', {})).status).toBe(503);
      await loginUser(app, 'alice', password);
    });
  });

  describe('a request that calls itself an app', () => {
    const asApp = { 'X-Client-Type': 'electron', Origin: 'null' };
    const cookieOnly = (res: { body: Body; cookies: string[] }) => {
      expect(res.body.accessToken).toEqual(expect.any(String));
      expect(res.body.refreshToken).toBeUndefined();
      expect(res.cookies.join()).toContain('refresh_token=');
    };

    it('gets the refresh token as a cookie, on every route', async () => {
      const made = await atAccountPage();
      cookieOnly(
        await post(
          'auth/oidc/create',
          { flow: made.flow, username: 'newcomer' },
          made.cookie,
          asApp,
        ),
      );

      const next = await signInAtProvider();
      cookieOnly(
        await post(
          'auth/oidc/resolve',
          { flow: next.flow },
          next.cookie,
          asApp,
        ),
      );

      person('alice-sub');
      const linking = await atAccountPage();
      cookieOnly(
        await post(
          'auth/oidc/link-existing',
          { flow: linking.flow, username: 'alice', password },
          linking.cookie,
          asApp,
        ),
      );
    });
  });

  describe('a forged callback (T1)', () => {
    it('does nothing without this attempt’s cookie', async () => {
      const victim = await begin();
      const attacker = await begin();
      const name = victim.cookie.split('=')[0];

      for (const cookie of [
        undefined,
        attacker.cookie,
        // the attacker's secret under the victim's cookie name
        `${name}=${attacker.cookie.split('=')[1]}`,
        // planted without the __Host- prefix
        victim.cookie.replace('__Host-', ''),
      ]) {
        const page = await arrive(victim.callback, cookie);
        expect([...page.query]).toEqual([
          ['error', ErrorCode.OIDC_FLOW_EXPIRED],
        ]);
      }
      expect(fake.requests).toEqual([]);

      // The person's own attempt is untouched
      const page = await arrive(victim.callback, victim.cookie);
      expect(page.query.get('error')).toBeNull();
    });

    it('does not resolve for another browser', async () => {
      await linkTo(aliceId, 'newcomer');
      const attempt = await signInAtProvider();
      const other = await begin();
      for (const cookie of [undefined, other.cookie]) {
        const res = await post(
          'auth/oidc/resolve',
          { flow: attempt.flow },
          cookie,
        );
        expect(res.body.errorCode).toBe(ErrorCode.OIDC_FLOW_EXPIRED);
      }
      expect((await resolve(attempt)).body.status).toBe('signedIn');
    });

    it('sends an unknown or missing state back without a request', async () => {
      for (const query of ['', '?state=nope&code=x']) {
        const page = await arrive(
          new URL(`${publicUrl}/api/auth/oidc/callback${query}`),
        );
        expect(page).toMatchObject({ origin: publicUrl, route: '#/oidc' });
        expect([...page.query]).toEqual([
          ['error', ErrorCode.OIDC_FLOW_EXPIRED],
        ]);
      }
      expect(fake.requests).toEqual([]);
    });

    it.each([
      ['a refusal', (url: URL) => url.searchParams.set('error', 'denied')],
      ['a wrong code', (url: URL) => url.searchParams.set('code', 'guess')],
      ['a wrong nonce', () => (fake.misbehaviour = { nonce: 'other' })],
    ])('ends the attempt on %s', async (_name, spoil) => {
      await linkTo(aliceId, 'newcomer');
      const attempt = await begin();
      spoil(attempt.callback);
      const page = await arrive(attempt.callback, attempt.cookie);
      expect([...page.query]).toEqual([
        ['flow', attempt.flow],
        ['error', ErrorCode.OIDC_PROVIDER_FAILED],
      ]);
      expect((await resolve(attempt)).body.errorCode).toBe(
        ErrorCode.OIDC_FLOW_EXPIRED,
      );
    });
  });

  describe('email is never proof (T3)', () => {
    it('does not link by an email in other capitals', async () => {
      person('mallory', {
        email: 'ALICE@example.COM',
        email_verified: true,
        preferred_username: 'alice',
      });
      const attempt = await signInAtProvider();
      const offer = await resolve(attempt);
      expect(offer.body).toMatchObject({
        status: 'newAccount',
        emailInUse: true,
      });
      expect(offer.body.accessToken).toBeUndefined();

      const taken = await create(attempt, 'ALICE');
      expect(taken.status).toBe(409);
      expect(taken.body.errorCode).toBe(ErrorCode.USERNAME_TAKEN);
      expect((await create(attempt, 'alice2')).status).toBe(200);
      await expect(userNamed('alice2')).resolves.toMatchObject({ email: null });
      await expect(identities(aliceId)).resolves.toEqual([]);
    });

    it('links the account that gives its password', async () => {
      const attempt = await atAccountPage();
      const res = await linkExisting(attempt, 'Alice');
      expect(res.status).toBe(200);
      expect(res.body.accessToken).toBeTruthy();
      await expect(identities(aliceId)).resolves.toMatchObject([
        { subject: 'newcomer', label: 'newcomer@provider.test' },
      ]);
      expect((await resolve(await signInAtProvider())).body.status).toBe(
        'signedIn',
      );
    });
  });

  describe('linking by password', () => {
    it('gives the same answer for no account and a wrong password, and lets them try again (T13)', async () => {
      const attempt = await atAccountPage();
      const wrong = await linkExisting(attempt, 'alice', 'not-it');
      const nobody = await linkExisting(attempt, 'nobody', 'not-it');
      expect(wrong.status).toBe(401);
      expect(nobody.body).toEqual(wrong.body);
      await expect(identities(aliceId)).resolves.toEqual([]);
      expect((await linkExisting(attempt, 'alice')).status).toBe(200);
    });

    it('counts guesses with the sign-in’s own counter (T4)', async () => {
      const limiter = app.get(AuthAttemptLimiter);
      await redis.del('login-fail-keys:alice');
      const keys = await redis.keys('login-fail:alice:*');
      if (keys.length) await redis.del(...keys);
      Reflect.set(limiter, 'enabled', true);
      try {
        const attempt = await atAccountPage();
        for (let i = 0; i < 10; i++) {
          expect((await linkExisting(attempt, 'alice', 'no')).status).toBe(401);
        }
        expect((await linkExisting(attempt, 'alice')).status).toBe(429);
        await request(app.getHttpServer())
          .post('/api/auth/login')
          .send({ username: 'alice', password })
          .expect(429);
      } finally {
        Reflect.set(limiter, 'enabled', false);
      }
    });

    it('asks no password without an attempt', async () => {
      const check = jest.spyOn(app.get(AuthService), 'validateUser');
      const res = await post('auth/oidc/link-existing', {
        flow: 'x'.repeat(43),
        username: 'alice',
        password,
      });
      expect(res.body.errorCode).toBe(ErrorCode.OIDC_FLOW_EXPIRED);
      expect(check).not.toHaveBeenCalled();
    });

    it('works with password sign-in off, but only for an account not yet linked', async () => {
      await db.instanceSettings.updateMany({ data: { passwordSignIn: false } });
      expect((await linkExisting(await atAccountPage(), 'alice')).status).toBe(
        200,
      );

      person('second');
      const res = await linkExisting(await atAccountPage(), 'alice');
      expect(res.status).toBe(409);
      expect(res.body.errorCode).toBe(ErrorCode.OIDC_ALREADY_LINKED);
      await expect(identities(aliceId)).resolves.toMatchObject([
        { subject: 'newcomer' },
      ]);
    });

    it('replaces the account’s old link while passwords sign in', async () => {
      await linkTo(aliceId, 'old-subject');
      expect((await linkExisting(await atAccountPage(), 'alice')).status).toBe(
        200,
      );
      await expect(identities(aliceId)).resolves.toMatchObject([
        { subject: 'newcomer' },
      ]);
    });

    it('refuses a person who is linked to another account meanwhile', async () => {
      const attempt = await atAccountPage();
      await linkTo(ownerId, 'newcomer');
      for (const res of [
        await linkExisting(attempt, 'alice'),
        await create(attempt, 'another'),
      ]) {
        expect(res.status).toBe(409);
        expect(res.body.errorCode).toBe(ErrorCode.OIDC_ALREADY_LINKED);
      }
    });

    it('refuses a banned account', async () => {
      await db.user.update({
        where: { id: aliceId },
        data: { banned: true },
      });
      const res = await linkExisting(await atAccountPage(), 'alice');
      expect(res.body.errorCode).toBe(ErrorCode.ACCOUNT_BANNED);
      await expect(identities(aliceId)).resolves.toEqual([]);
    });
  });

  describe('new accounts', () => {
    it('asks the second of two with one username again', async () => {
      const one = await atAccountPage();
      person('other');
      const two = await atAccountPage();
      // Both pass the look; the unique index decides
      jest
        .spyOn(app.get(UserService), 'checkForFieldConflicts')
        .mockResolvedValueOnce()
        .mockResolvedValueOnce();

      const both = await Promise.all([
        create(one, 'wanted'),
        create(two, 'wanted'),
      ]);
      const lost = both.findIndex((r) => r.status !== 200);
      expect(both.map((r) => r.status).sort()).toEqual([200, 409]);
      expect(both[lost].body.errorCode).toBe(ErrorCode.USERNAME_TAKEN);
      expect((await create([one, two][lost], 'wanted-2')).status).toBe(200);
    });

    it('joins the invite’s communities', async () => {
      const community = await db.community.create({
        data: { name: 'Invited' },
      });
      await db.instanceInvite.create({
        data: {
          code: 'with-community',
          defaultCommunities: { create: { communityId: community.id } },
        },
      });
      const attempt = await atAccountPage();
      const bad = await create(attempt, 'guest', 'no-such-code');
      expect(bad.status).toBe(404);
      await expect(userNamed('guest')).resolves.toBeNull();

      expect((await create(attempt, 'guest', 'with-community')).status).toBe(
        200,
      );
      await expect(
        db.membership.count({
          where: {
            communityId: community.id,
            userId: (await userNamed('guest'))!.id,
          },
        }),
      ).resolves.toBe(1);
    });

    it('join a custom link’s community, also on an invite-only server', async () => {
      const community = await db.community.create({
        data: { name: 'Linked' },
      });
      await db.communityCustomLink.create({
        data: { communityId: community.id, name: 'our-name' },
      });
      await db.instanceSettings.updateMany({
        data: { registrationMode: 'INVITE_ONLY' },
      });

      expect(
        (await create(await atAccountPage(), 'guest', 'Our-Name')).status,
      ).toBe(200);

      const guest = (await userNamed('guest'))!;
      expect(guest.role).toBe('USER');
      await expect(
        db.membership.count({
          where: { communityId: community.id, userId: guest.id },
        }),
      ).resolves.toBe(1);
      await expect(
        db.communityCustomLink.findUnique({ where: { name: 'our-name' } }),
      ).resolves.toMatchObject({ uses: 1 });
    });

    it('are made with registration closed', async () => {
      await db.instanceSettings.updateMany({
        data: { registrationMode: 'CLOSED' },
      });
      await request(app.getHttpServer())
        .post('/api/users')
        .send({ username: 'walk-in', password, code: E2E_INVITE_CODE })
        .expect(403);
      expect((await create(await atAccountPage(), 'walk-in')).status).toBe(200);
    });

    it('are not made with auto register off', async () => {
      await settings({ autoRegister: false });
      const attempt = await signInAtProvider();
      expect((await resolve(attempt)).body.canCreate).toBe(false);
      const res = await create(attempt, 'walk-in');
      expect(res.status).toBe(403);
      expect(res.body.errorCode).toBe(ErrorCode.OIDC_NO_NEW_ACCOUNTS);
      expect((await linkExisting(attempt, 'alice')).status).toBe(200);
    });

    it('are refused when the email belongs to a banned account', async () => {
      await db.user.update({
        where: { id: aliceId },
        data: { banned: true },
      });
      person('returning', { email: 'alice@EXAMPLE.com' });
      const res = await create(await atAccountPage(), 'fresh-start');
      expect(res.status).toBe(401);
      expect(res.body.errorCode).toBe(ErrorCode.ACCOUNT_BANNED);
      await expect(userNamed('fresh-start')).resolves.toBeNull();
    });
  });

  describe('changes during a sign-in', () => {
    it('stops at the callback when the settings changed (T14)', async () => {
      const attempt = await begin();
      await changeSettings();
      const page = await arrive(attempt.callback, attempt.cookie);
      expect(page.query.get('error')).toBe(ErrorCode.OIDC_FLOW_EXPIRED);
      expect(fake.requests).not.toContain('POST /token');
    });

    it('stops at resolve, create and link when the settings changed (T14)', async () => {
      await linkTo(aliceId, 'newcomer');
      const linked = await signInAtProvider();
      await changeSettings();
      expect((await resolve(linked)).body.errorCode).toBe(
        ErrorCode.OIDC_FLOW_EXPIRED,
      );

      person('fresh');
      const attempt = await atAccountPage();
      await changeSettings();
      for (const res of [
        await create(attempt, 'fresh'),
        await linkExisting(attempt, 'owner'),
      ]) {
        expect(res.body.errorCode).toBe(ErrorCode.OIDC_FLOW_EXPIRED);
      }
      await expect(userNamed('fresh')).resolves.toBeNull();
    });

    it('refuses a banned linked account', async () => {
      await linkTo(aliceId, 'newcomer');
      const attempt = await signInAtProvider();
      await db.user.update({
        where: { id: aliceId },
        data: { banned: true },
      });
      const res = await resolve(attempt);
      expect(res.status).toBe(401);
      expect(res.body.errorCode).toBe(ErrorCode.ACCOUNT_BANNED);
      expect((await create(attempt, 'evade')).status).toBe(400);
    });

    it('refuses a link removed during the sign-in (T15)', async () => {
      const link = await linkTo(aliceId, 'newcomer');
      const attempt = await signInAtProvider();
      const auth = app.get(AuthService);
      const issue = auth.issueLoginTokens.bind(
        auth,
      ) as AuthService['issueLoginTokens'];
      jest
        .spyOn(auth, 'issueLoginTokens')
        .mockImplementationOnce(async (...args) => {
          await db.userIdentity.delete({ where: { id: link.id } });
          return issue(...args);
        });
      const before = await sessions(aliceId);
      expect((await resolve(attempt)).status).toBe(401);
      await expect(sessions(aliceId)).resolves.toBe(before);
      expect((await create(attempt, 'evade')).status).toBe(400);
    });
  });

  it('logs no code, state, token or claim (T16)', async () => {
    person('quiet-subject', { email: 'quiet@provider.test', name: 'Quiet Q' });
    const attempt = await atAccountPage();
    const made = await create(attempt, 'quiet-user');
    const failed = await begin();
    fake.misbehaviour = { audience: 'someone-else' };
    await arrive(failed.callback, failed.cookie);

    const log = logger.dump();
    expect(log).toContain('created by a provider sign-in');
    expect(log).toContain('Provider sign-in failed');
    const provider = await app.get(OidcSettingsService).getProvider();
    for (const value of [
      attempt.callback.searchParams.get('code')!,
      attempt.callback.searchParams.get('state')!,
      failed.callback.searchParams.get('code')!,
      attempt.cookie.split('=')[1],
      made.body.accessToken!,
      provider!.clientSecret,
      'quiet-subject',
      'quiet@provider.test',
      'Quiet Q',
    ]) {
      expect(log).not.toContain(value);
    }
  });

  describe('turning passwords off after a real sign-in', () => {
    const patch = (body: object) =>
      request(app.getHttpServer())
        .patch('/api/instance/oidc')
        .set('Authorization', `Bearer ${ownerToken}`)
        .send(body);
    const signInOwner = async () => resolve(await signInAtProvider());
    const command = async (name: 'disable-password-login') => {
      const lines: string[] = [];
      await run(
        { name, args: [] },
        {
          db: db,
          env: process.env,
          log: (line) => lines.push(line),
          sessions: { connect: jest.fn(), end: jest.fn() },
        },
      );
      return lines;
    };

    beforeEach(async () => {
      await linkTo(ownerId, 'owner-sub');
      person('owner-sub');
    });

    it('works on the page once the owner signed in', async () => {
      const early = await patch({ passwordSignIn: false }).expect(400);
      expect((early.body as Body).message).toContain('Sign in once');

      expect((await signInOwner()).body.status).toBe('signedIn');

      await patch({ passwordSignIn: false }).expect(200);
    });

    it('is refused with wrong credentials, on the page and the server', async () => {
      await signInOwner();
      await patch({ clientSecret: 'wrong-secret' }).expect(200);

      const attempt = await begin();
      const page = await arrive(attempt.callback, attempt.cookie);
      expect(page.query.get('error')).toBe(ErrorCode.OIDC_PROVIDER_FAILED);

      await patch({ passwordSignIn: false }).expect(400);
      await expect(command('disable-password-login')).rejects.toThrow(
        'Sign in once with your provider first, then turn passwords off.',
      );
      await expect(loginUser(app, 'owner', password)).resolves.toBeDefined();

      await patch({ clientSecret: fake.clientSecret }).expect(200);
      expect((await signInOwner()).body.status).toBe('signedIn');
      await expect(command('disable-password-login')).resolves.toContain(
        'Password sign-in is now off.',
      );
    });
  });
});
