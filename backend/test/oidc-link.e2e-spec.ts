import { createHash, randomBytes, randomUUID } from 'crypto';
import * as request from 'supertest';
import type Redis from 'ioredis';
import { ErrorCode } from '@semaphore-chat/shared';
import {
  CapturingLogger,
  createE2eApp,
  E2eApp,
  getSetCookies,
  LoginResult,
  loginUser,
  registerUser,
  resetDatabase,
  seedInstanceInvite,
} from './helpers/e2e-app';
import { FakeOidcProvider } from './helpers/fake-oidc-provider';
import { lockHarness } from './helpers/lock-harness';
import { EventEmitter2 } from '@nestjs/event-emitter';
import { AuthService } from '@/auth/auth.service';
import {
  AuthDesktopSignInEvent,
  RoomEvents,
} from '@/rooms/room-subscription.events';
import { DatabaseService } from '@/database/database.service';
import { OidcPictureService } from '@/oidc/oidc-picture.service';
import { REDIS_CLIENT } from '@/redis/redis.constants';

interface Body {
  status?: string;
  url?: string;
  flow?: string;
  label?: string | null;
  code?: string;
  accessToken?: string;
  errorCode?: string;
  hasPassword?: boolean;
  passwordSignIn?: boolean;
  provider?: { linked: boolean; label: string | null } | null;
}

interface Attempt {
  flow: string;
  cookie: string;
  url: URL;
  callback: URL;
}

/** A 1x1 PNG. */
const PNG = Buffer.from(
  'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==',
  'base64',
);

/**
 * Linking and unlinking, approving an app through the provider, the picture and
 * the admin claim (#287), against real Postgres + Redis and a fake provider.
 */
describe('OIDC linking and app approval (e2e)', () => {
  let app: E2eApp;
  let db: DatabaseService;
  let redis: Redis;
  let fake: FakeOidcProvider;
  let owner: LoginResult;
  let alice: LoginResult;
  let ownerId: string;
  let aliceId: string;

  const environment = { ...process.env };
  const password = 'Password123!';
  const publicUrl = 'https://chat.test';
  const { hold, waitBlocked } = lockHarness(() => db);

  const server = () => app.getHttpServer();
  const pkce = () => {
    const verifier = randomBytes(32).toString('base64url');
    const challenge = createHash('sha256').update(verifier).digest('base64url');
    return { verifier, challenge };
  };

  const post = async (
    path: string,
    body: object,
    who: { token?: string; cookie?: string } = {},
  ) => {
    const req = request(server()).post(`/api/${path}`);
    if (who.token) req.set('Authorization', `Bearer ${who.token}`);
    if (who.cookie) req.set('Cookie', who.cookie);
    const res = await req.send(body);
    return {
      status: res.status,
      body: res.body as Body,
      cookies: getSetCookies(res),
    };
  };

  const attemptFrom = (res: {
    status: number;
    body: Body;
    cookies: string[];
  }): Attempt => {
    expect(res.status).toBe(200);
    return {
      flow: res.body.flow!,
      cookie: res.cookies.find((c) => c.includes('oidc-'))!.split(';')[0],
      url: new URL(res.body.url!),
      callback: fake.authorize(res.body.url!),
    };
  };
  const arrive = async (callback: URL, cookie?: string) => {
    const req = request(server()).get(`${callback.pathname}${callback.search}`);
    if (cookie) req.set('Cookie', cookie);
    const res = await req.expect(302);
    const [, search] = new URL(res.headers.location).hash.split('?');
    return new URLSearchParams(search);
  };
  const back = async (attempt: Attempt) => {
    const query = await arrive(attempt.callback, attempt.cookie);
    expect(query.get('error')).toBeNull();
    return attempt;
  };
  const resolve = (a: Attempt) =>
    post('auth/oidc/resolve', { flow: a.flow }, { cookie: a.cookie });

  const startLink = (who: LoginResult, pass = password) =>
    post(
      'auth/oidc/start-linked',
      { purpose: 'link', password: pass },
      { token: who.accessToken },
    );
  /** As far as "Connect alice@... to your account?". */
  const toConfirm = async (who: LoginResult) => {
    const attempt = await back(attemptFrom(await startLink(who)));
    const res = await resolve(attempt);
    expect(res.body.status).toBe('confirmLink');
    return attempt;
  };
  const confirmLink = (a: Attempt, who: LoginResult) =>
    post(
      'auth/oidc/confirm-link',
      { flow: a.flow },
      { token: who.accessToken, cookie: a.cookie },
    );
  const startConfirm = (who: LoginResult, codeChallenge: string) =>
    post(
      'auth/oidc/start-linked',
      { purpose: 'confirm', codeChallenge },
      { token: who.accessToken },
    );
  /** A finished `confirm` attempt. */
  const confirmed = async (who: LoginResult, codeChallenge: string) => {
    const attempt = await back(
      attemptFrom(await startConfirm(who, codeChallenge)),
    );
    expect((await resolve(attempt)).body).toEqual({ status: 'confirmed' });
    return attempt;
  };
  const approve = (
    who: LoginResult,
    codeChallenge: string,
    oidcFlow: string,
    extra: object = {},
  ) =>
    post(
      'auth/desktop/authorize',
      { codeChallenge, codeChallengeMethod: 'S256', oidcFlow, ...extra },
      { token: who.accessToken },
    );
  const unlink = (who: LoginResult, pass = password) =>
    post('auth/oidc/unlink', { password: pass }, { token: who.accessToken });

  const person = (sub: string, claims: object = {}) => {
    fake.claims = {
      sub,
      email: `${sub}@provider.test`,
      preferred_username: sub,
      ...claims,
    };
  };
  const linkTo = (userId: string, subject: string) =>
    db.userIdentity.create({
      data: { userId, issuer: fake.issuer, subject },
    });
  const identities = (userId: string) =>
    db.userIdentity.findMany({ where: { userId } });
  const passwordSignIn = (on: boolean) =>
    db.instanceSettings.updateMany({ data: { passwordSignIn: on } });
  const flowRecord = async (flow: string) => {
    const value = await redis.get(`auth:oidc-flow:${flow}`);
    return value ? (JSON.parse(value) as Record<string, unknown>) : null;
  };
  const patchFlow = async (flow: string, patch: object) =>
    redis.set(
      `auth:oidc-flow:${flow}`,
      JSON.stringify({ ...(await flowRecord(flow)), ...patch }),
      'KEEPTTL',
    );

  beforeAll(async () => {
    process.env.OIDC_ALLOW_INSECURE_HTTP = 'true';
    delete process.env.PUBLIC_APP_URL;
    fake = await FakeOidcProvider.start();
    app = await createE2eApp({ logger: new CapturingLogger() });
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
    await resetDatabase(app);
    await seedInstanceInvite(app);
    ownerId = (await registerUser(app, { username: 'owner', password })).id;
    aliceId = (await registerUser(app, { username: 'alice', password })).id;
    owner = await loginUser(app, 'owner', password);
    alice = await loginUser(app, 'alice', password);
    await request(server())
      .patch('/api/instance/oidc')
      .set('Authorization', `Bearer ${owner.accessToken}`)
      .send({
        enabled: true,
        issuerUrl: fake.issuer,
        clientId: fake.clientId,
        clientSecret: fake.clientSecret,
        publicUrl,
        adminClaim: 'chat_role',
      })
      .expect(200);
    fake.reset();
    person('alice-at-provider');
  });

  describe('linking from settings', () => {
    it('saves nothing until the person confirms', async () => {
      const attempt = await back(attemptFrom(await startLink(alice)));
      const offer = await resolve(attempt);
      expect(offer.body).toEqual({
        status: 'confirmLink',
        label: 'alice-at-provider@provider.test',
      });
      await expect(identities(aliceId)).resolves.toEqual([]);

      const done = await confirmLink(attempt, alice);
      expect(done.status).toBe(200);
      expect(done.body).toMatchObject({
        hasPassword: true,
        passwordSignIn: true,
        provider: {
          linked: true,
          label: 'alice-at-provider@provider.test',
        },
      });
      await expect(identities(aliceId)).resolves.toMatchObject([
        { subject: 'alice-at-provider' },
      ]);
      expect((await confirmLink(attempt, alice)).status).toBe(400);
    });

    it('needs the password first', async () => {
      const wrong = await startLink(alice, 'not-it');
      expect(wrong.status).toBe(403);
      expect(wrong.cookies.join()).not.toContain('oidc-');
      await db.user.update({
        where: { id: aliceId },
        data: { hashedPassword: null },
      });
      expect((await startLink(alice)).body.errorCode).toBe(
        ErrorCode.NO_PASSWORD,
      );
    });

    it("replaces the account's link", async () => {
      await linkTo(aliceId, 'old-subject');
      const attempt = await toConfirm(alice);
      expect((await confirmLink(attempt, alice)).status).toBe(200);
      await expect(identities(aliceId)).resolves.toMatchObject([
        { subject: 'alice-at-provider' },
      ]);
    });

    it('refuses a person linked to another account', async () => {
      await linkTo(ownerId, 'alice-at-provider');
      const attempt = await back(attemptFrom(await startLink(alice)));
      const res = await resolve(attempt);
      expect(res.status).toBe(409);
      expect(res.body.errorCode).toBe(ErrorCode.OIDC_ALREADY_LINKED);
    });

    it('refuses one linked elsewhere since the question', async () => {
      const attempt = await toConfirm(alice);
      await linkTo(ownerId, 'alice-at-provider');
      expect((await confirmLink(attempt, alice)).body.errorCode).toBe(
        ErrorCode.OIDC_ALREADY_LINKED,
      );
      await expect(identities(aliceId)).resolves.toEqual([]);
    });

    it('gives a link attempt no way to sign in or make an account', async () => {
      const attempt = await toConfirm(alice);
      const body = { flow: attempt.flow, username: 'newname', password };
      for (const route of ['create', 'link-existing']) {
        const res = await post(`auth/oidc/${route}`, body, {
          cookie: attempt.cookie,
        });
        expect(res.status).toBe(400);
      }
    });
  });

  // T2: GHSA-7j23-rprg-3g5q and CVE-2025-43856, replayed
  describe('an attempt from another session', () => {
    it('never links the victim: their browser has no cookie for it', async () => {
      // The attacker (owner) starts, and sends the victim the provider's page
      const attempt = attemptFrom(await startLink(owner));
      const query = await arrive(attempt.callback);
      expect(query.get('error')).toBe(ErrorCode.OIDC_FLOW_EXPIRED);
      expect(query.get('flow')).toBeNull();
      expect(fake.requests).not.toContain('POST /token');
      expect((await confirmLink(attempt, alice)).status).toBe(400);
      expect((await confirmLink(attempt, owner)).status).toBe(400);
      await expect(db.userIdentity.count()).resolves.toBe(0);
    });

    it('cannot be confirmed by another user, even with its cookie', async () => {
      const attempt = await toConfirm(owner);
      const res = await confirmLink(attempt, alice);
      expect(res.body.errorCode).toBe(ErrorCode.OIDC_FLOW_EXPIRED);
      await expect(db.userIdentity.count()).resolves.toBe(0);
    });

    it('cannot be confirmed by another session of the same user', async () => {
      const attempt = await toConfirm(alice);
      const other = await loginUser(app, 'alice', password);
      expect((await confirmLink(attempt, other)).status).toBe(400);
      await expect(identities(aliceId)).resolves.toEqual([]);
    });

    it('cannot be confirmed without the cookie or the bearer header', async () => {
      const attempt = await toConfirm(alice);
      const noCookie = await post(
        'auth/oidc/confirm-link',
        { flow: attempt.flow },
        { token: alice.accessToken },
      );
      expect(noCookie.status).toBe(400);
      const cookieOnly = await post(
        'auth/oidc/confirm-link',
        { flow: attempt.flow },
        {
          cookie: `${attempt.cookie}; access_token=${alice.accessToken}`,
        },
      );
      expect(cookieOnly.status).toBe(401);
      await expect(identities(aliceId)).resolves.toEqual([]);
    });

    it('stops working at sign-out', async () => {
      const attempt = await toConfirm(alice);
      await request(server())
        .post('/api/auth/logout')
        .set('Authorization', `Bearer ${alice.accessToken}`)
        .set('Cookie', alice.refreshCookie)
        .send({})
        .expect(201);
      expect((await confirmLink(attempt, alice)).status).toBe(401);
      await expect(identities(aliceId)).resolves.toEqual([]);
    });

    it("stops working once the session's tokens are gone", async () => {
      const attempt = await toConfirm(alice);
      // A revocation whose access token blacklist has not caught up
      await db.refreshToken.deleteMany({ where: { userId: aliceId } });
      expect((await confirmLink(attempt, alice)).status).toBe(401);
      await expect(identities(aliceId)).resolves.toEqual([]);
    });
  });

  describe('approving an app', () => {
    beforeEach(() => linkTo(aliceId, 'alice-at-provider'));

    it('approves once, and the app gets its session', async () => {
      const { verifier, challenge } = pkce();
      const started = await startConfirm(alice, challenge);
      expect(new URL(started.body.url!).searchParams.get('prompt')).toBe(
        'login',
      );
      const attempt = await back(attemptFrom(started));
      await resolve(attempt);

      const both = await Promise.all([
        approve(alice, challenge, attempt.flow),
        approve(alice, challenge, attempt.flow),
      ]);
      expect(both.map((r) => r.status).sort()).toEqual([200, 400]);
      const code = both.find((r) => r.status === 200)!.body.code!;
      const redeemed = await post('auth/desktop/token', {
        code,
        codeVerifier: verifier,
      });
      expect(redeemed.status).toBe(200);
      expect(redeemed.body.accessToken).toBeTruthy();
      expect((await approve(alice, challenge, attempt.flow)).status).toBe(400);
    });

    it('works for someone who was signed out in the browser', async () => {
      const { challenge } = pkce();
      const attempt = await back(
        attemptFrom(
          await post('auth/oidc/start', { codeChallenge: challenge }),
        ),
      );
      const signedIn = await resolve(attempt);
      const browser = {
        ...alice,
        accessToken: signedIn.body.accessToken!,
      };
      // Not their other session
      expect((await approve(alice, challenge, attempt.flow)).status).toBe(400);
      expect((await approve(browser, challenge, attempt.flow)).status).toBe(
        200,
      );
    });

    it('is only for the challenge, user and session it was made for', async () => {
      const { challenge } = pkce();
      const attempt = await confirmed(alice, challenge);
      const otherSession = await loginUser(app, 'alice', password);
      for (const [who, asked] of [
        [alice, pkce().challenge],
        [owner, challenge],
        [otherSession, challenge],
      ] as const) {
        const res = await approve(who, asked, attempt.flow);
        expect(res.body.errorCode).toBe(ErrorCode.OIDC_FLOW_EXPIRED);
      }
      // None of those used it up
      expect((await approve(alice, challenge, attempt.flow)).status).toBe(200);
    });

    it('takes a password or a flow, not both', async () => {
      const { challenge } = pkce();
      const attempt = await confirmed(alice, challenge);
      const res = await approve(alice, challenge, attempt.flow, { password });
      expect(res.status).toBe(400);
    });

    it('lapses after 5 minutes', async () => {
      const { challenge } = pkce();
      const attempt = await confirmed(alice, challenge);
      await patchFlow(attempt.flow, {
        returnedAt: Date.now() - 5 * 60 * 1000 - 1000,
      });
      expect((await approve(alice, challenge, attempt.flow)).status).toBe(400);
    });

    it('is refused when the provider did not ask again', async () => {
      const { challenge } = pkce();
      fake.misbehaviour.authTime = Math.floor(Date.now() / 1000) - 3600;
      const attempt = await confirmed(alice, challenge);
      const res = await approve(alice, challenge, attempt.flow);
      expect(res.status).toBe(403);
      expect(res.body.errorCode).toBe(ErrorCode.OIDC_PROVIDER_FAILED);
    });

    it('is accepted from a provider that sends no auth_time', async () => {
      const { challenge } = pkce();
      fake.misbehaviour.noAuthTime = true;
      const attempt = await confirmed(alice, challenge);
      expect((await approve(alice, challenge, attempt.flow)).status).toBe(200);
    });

    it('is refused once unlinked, or after the settings changed', async () => {
      const { challenge } = pkce();
      const first = await confirmed(alice, challenge);
      await db.userIdentity.deleteMany({ where: { userId: aliceId } });
      expect((await approve(alice, challenge, first.flow)).status).toBe(400);

      await linkTo(aliceId, 'alice-at-provider');
      const second = await confirmed(alice, challenge);
      await db.oidcSettings.update({
        where: { id: 1 },
        data: { revision: { increment: 1 } },
      });
      expect((await approve(alice, challenge, second.flow)).status).toBe(400);
    });

    it('never comes from a proof made for a sign-in code', async () => {
      const { challenge } = pkce();
      const attempt = await back(
        attemptFrom(
          await post(
            'auth/oidc/start-linked',
            {
              purpose: 'confirm',
              codeChallenge: challenge,
              confirmFor: 'makeCode',
            },
            { token: alice.accessToken },
          ),
        ),
      );
      await resolve(attempt);

      const res = await approve(alice, challenge, attempt.flow);
      expect(res.body.errorCode).toBe(ErrorCode.OIDC_FLOW_EXPIRED);
    });

    it('never comes from a link attempt', async () => {
      const { challenge } = pkce();
      const attempt = await toConfirm(alice);
      expect((await approve(alice, challenge, attempt.flow)).status).toBe(400);
    });

    it('refuses somebody else at the provider', async () => {
      const { challenge } = pkce();
      const started = await startConfirm(alice, challenge);
      person('a-stranger');
      const attempt = await back(attemptFrom(started));
      const res = await resolve(attempt);
      expect(res.status).toBe(403);
      expect(res.body.errorCode).toBe(ErrorCode.OIDC_NOT_LINKED);
      expect((await approve(alice, challenge, attempt.flow)).status).toBe(400);
    });

    it('cannot start for an account that is not linked', async () => {
      const res = await startConfirm(owner, pkce().challenge);
      expect(res.body.errorCode).toBe(ErrorCode.OIDC_NOT_LINKED);
    });
  });

  describe('unlink', () => {
    beforeEach(async () => {
      await linkTo(ownerId, 'owner-at-provider');
      await linkTo(aliceId, 'alice-at-provider');
    });

    it('removes the link, for the password', async () => {
      expect((await unlink(alice, 'not-it')).status).toBe(403);
      await expect(identities(aliceId)).resolves.toHaveLength(1);
      const res = await unlink(alice);
      expect(res.body.provider).toMatchObject({ linked: false, label: null });
      await expect(identities(aliceId)).resolves.toEqual([]);
      await expect(identities(ownerId)).resolves.toHaveLength(1);
    });

    it('is refused while password sign-in is off', async () => {
      await passwordSignIn(false);
      const res = await unlink(alice);
      expect(res.status).toBe(403);
      expect(res.body.errorCode).toBe(ErrorCode.PASSWORD_SIGN_IN_OFF);
      await expect(identities(aliceId)).resolves.toHaveLength(1);
    });

    it('is refused for an account without a password', async () => {
      await db.user.update({
        where: { id: aliceId },
        data: { hashedPassword: null },
      });
      expect((await unlink(alice)).body.errorCode).toBe(ErrorCode.NO_PASSWORD);
      await expect(identities(aliceId)).resolves.toHaveLength(1);
    });

    it('waits for a save that is turning password sign-in off', async () => {
      // What a save or `disable-password-login` holds while it decides
      const save = hold((tx) =>
        tx.oidcSettings.update({
          where: { id: 1 },
          data: { revision: { increment: 1 } },
        }),
      );
      await save.locked;
      const pending = unlink(owner);
      try {
        await waitBlocked(1);
      } finally {
        // Also on a failure: a held row would fail the tests after this one
        await save.release((tx) =>
          tx.instanceSettings.updateMany({ data: { passwordSignIn: false } }),
        );
      }
      const res = await pending;
      expect(res.body.errorCode).toBe(ErrorCode.PASSWORD_SIGN_IN_OFF);
      await expect(identities(ownerId)).resolves.toHaveLength(1);
    });
  });

  it('tells a signed-in account how it can sign in', async () => {
    const res = await request(server())
      .get('/api/auth/methods')
      .set('Authorization', `Bearer ${alice.accessToken}`)
      .expect(200);
    expect(res.body).toEqual({
      hasPassword: true,
      passwordSignIn: true,
      provider: {
        buttonText: 'Sign in with your provider',
        linked: false,
        label: null,
      },
    });
    await request(server()).get('/api/auth/methods').expect(401);
  });

  describe('the admin claim', () => {
    const signInWith = async (chat_role: unknown) => {
      person('alice-at-provider', { chat_role });
      const attempt = await back(
        attemptFrom(await post('auth/oidc/start', {})),
      );
      const res = await resolve(attempt);
      expect(res.body.status).toBe('signedIn');
    };
    /** With a session opened before any claim arrived. */
    const adminList = () =>
      request(server())
        .get('/api/users/admin/list')
        .set('Authorization', `Bearer ${alice.accessToken}`);

    beforeEach(() => linkTo(aliceId, 'alice-at-provider'));

    it('gives and takes the Instance Admin role, in open sessions too', async () => {
      await adminList().expect(403);
      await signInWith('admin');
      await adminList().expect(200);
      await signInWith('admin');
      for (const other of ['owner', 'Admin', ['admin'], undefined]) {
        await signInWith(other);
      }
      await adminList().expect(200);
      await expect(
        db.user.findUnique({ where: { id: aliceId } }),
      ).resolves.toMatchObject({ role: 'USER' });
      await signInWith('user');
      await adminList().expect(403);
    });

    it('gives nothing to a sign-in that is then refused', async () => {
      const auth = app.get(AuthService);
      const real = auth.issueLoginTokens.bind(
        auth,
      ) as AuthService['issueLoginTokens'];
      jest
        .spyOn(auth, 'issueLoginTokens')
        .mockImplementation(async (...a: Parameters<typeof real>) => {
          await db.userIdentity.deleteMany({ where: { userId: aliceId } });
          return real(...a);
        });
      person('alice-at-provider', { chat_role: 'admin' });
      const attempt = await back(
        attemptFrom(await post('auth/oidc/start', {})),
      );
      expect((await resolve(attempt)).status).toBe(401);
      await expect(
        db.userRoles.count({
          where: { userId: aliceId, isInstanceRole: true },
        }),
      ).resolves.toBe(0);
    });

    it('is taken away by a confirmation, without a new session', async () => {
      await signInWith('admin');
      await adminList().expect(200);
      person('alice-at-provider', { chat_role: 'user' });
      await confirmed(alice, pkce().challenge);
      await adminList().expect(403);
    });

    it('leaves an owner alone', async () => {
      await db.userIdentity.deleteMany();
      await linkTo(ownerId, 'alice-at-provider');
      const before = await db.userRoles.findMany({
        where: { userId: ownerId },
      });
      for (const claim of ['admin', 'user']) {
        await signInWith(claim);
        await expect(
          db.userRoles.findMany({ where: { userId: ownerId } }),
        ).resolves.toEqual(before);
      }
      await expect(
        db.user.findUnique({ where: { id: ownerId } }),
      ).resolves.toMatchObject({ role: 'OWNER' });
    });
  });

  describe('an admin removing a link', () => {
    const remove = (who: LoginResult, userId: string) =>
      request(server())
        .delete(`/api/users/admin/${userId}/provider-link`)
        .set('Authorization', `Bearer ${who.accessToken}`);
    const signInWithProvider = async () =>
      resolve(await back(attemptFrom(await post('auth/oidc/start', {}))));
    const linkedInList = async () => {
      const res = await request(server())
        .get('/api/users/admin/list')
        .set('Authorization', `Bearer ${owner.accessToken}`)
        .expect(200);
      const { users } = res.body as {
        users: { id: string; linked: boolean }[];
      };
      return Object.fromEntries(users.map((u) => [u.id, u.linked]));
    };

    beforeEach(() => linkTo(aliceId, 'alice-at-provider'));

    it("keeps an owner's own link while password sign-in is off", async () => {
      await linkTo(ownerId, 'owner-at-provider');
      await passwordSignIn(false);

      const res = await remove(owner, ownerId);

      expect(res.status).toBe(403);
      expect(res.body).toMatchObject({
        errorCode: 'PASSWORD_SIGN_IN_OFF',
        message:
          "You can't remove your own provider link while password sign-in is off",
      });
      await expect(identities(ownerId)).resolves.toHaveLength(1);
      // Someone else's link may still be removed
      await remove(owner, aliceId).expect(200);
      // And their own once passwords are back
      await passwordSignIn(true);
      await remove(owner, ownerId).expect(200);
      await expect(identities(ownerId)).resolves.toEqual([]);
    });

    it('takes the way in away, and ends the sessions', async () => {
      await expect(linkedInList()).resolves.toEqual({
        [ownerId]: false,
        [aliceId]: true,
      });

      const res = await remove(owner, aliceId);

      expect(res.status).toBe(200);
      expect(res.body).toMatchObject({ id: aliceId, linked: false });
      await expect(identities(aliceId)).resolves.toEqual([]);
      await request(server())
        .get('/api/auth/methods')
        .set('Authorization', `Bearer ${alice.accessToken}`)
        .expect(401);
      await expect(
        db.refreshToken.count({ where: { userId: aliceId } }),
      ).resolves.toBe(0);
      expect((await signInWithProvider()).body.status).toBe('newAccount');
    });

    it('is kept by a password reset, whose answer says so', async () => {
      const res = await request(server())
        .patch(`/api/users/admin/${aliceId}/password`)
        .set('Authorization', `Bearer ${owner.accessToken}`)
        .send({ password: 'Another456!' });

      expect(res.status).toBe(200);
      expect(res.body).toMatchObject({ linked: true });
      await expect(identities(aliceId)).resolves.toHaveLength(1);
    });

    it('has the guards of the password reset', async () => {
      await linkTo(ownerId, 'owner-at-provider');
      expect((await remove(alice, ownerId)).status).toBe(403);

      // With the Instance Admin role, still not an owner's
      person('alice-at-provider', { chat_role: 'admin' });
      await signInWithProvider();
      const res = await remove(alice, ownerId);

      expect(res.status).toBe(403);
      expect((res.body as { message: string }).message).toContain(
        "another owner's provider link",
      );
      await expect(identities(ownerId)).resolves.toHaveLength(1);
    });
  });

  describe('with password sign-in off', () => {
    const admin = (
      method: 'patch' | 'delete',
      path: string,
      body?: object,
      who: LoginResult = owner,
    ) => {
      const req = request(server())
        [method](`/api/users/admin/${path}`)
        .set('Authorization', `Bearer ${who.accessToken}`);
      return body ? req.send(body) : req;
    };
    const message = (res: { body: unknown }) =>
      (res.body as { message: string }).message;

    // alice is the only owner connected; `owner` isn't
    beforeEach(async () => {
      await admin('patch', `${aliceId}/role`, { role: 'OWNER' }).expect(200);
      await linkTo(aliceId, 'alice-at-provider');
      await passwordSignIn(false);
    });

    it('keeps the last linked owner’s link', async () => {
      const res = await admin('delete', `${aliceId}/provider-link`);
      expect(res.status).toBe(403);
      expect(message(res)).toContain('only owner connected');
      await expect(identities(aliceId)).resolves.toHaveLength(1);
    });

    it('keeps the last linked owner an owner', async () => {
      const res = await admin('patch', `${aliceId}/role`, { role: 'USER' });
      expect(res.status).toBe(403);
      expect(message(res)).toContain('only owner connected');
      await expect(
        db.user.findUnique({ where: { id: aliceId } }),
      ).resolves.toMatchObject({ role: 'OWNER' });
    });

    it('does not ban or delete them', async () => {
      const banned = await admin('patch', `${aliceId}/ban`, { banned: true });
      expect(banned.status).toBe(403);
      expect((await admin('delete', aliceId)).status).toBe(403);
      await expect(
        db.user.findUnique({ where: { id: aliceId } }),
      ).resolves.toMatchObject({ banned: false });
    });

    it('lets one go while another owner is linked', async () => {
      await linkTo(ownerId, 'owner-at-provider');
      await admin('delete', `${aliceId}/provider-link`).expect(200);
      // Which leaves `owner` as the only one
      await admin('patch', `${aliceId}/role`, { role: 'USER' }).expect(200);
    });

    it('does not stop the same changes with passwords on', async () => {
      await passwordSignIn(true);
      await admin('delete', `${aliceId}/provider-link`).expect(200);
      await admin('patch', `${aliceId}/role`, { role: 'USER' }).expect(200);
    });
  });

  it('counts only links to the current provider as linked', async () => {
    await db.userIdentity.create({
      data: {
        userId: aliceId,
        issuer: 'https://old.test',
        subject: 'alice-there',
      },
    });
    const res = await request(server())
      .get(`/api/users/admin/${aliceId}`)
      .set('Authorization', `Bearer ${owner.accessToken}`)
      .expect(200);
    expect(res.body).toMatchObject({ linked: false });
  });

  describe('telling the account about a link', () => {
    const alerts = () => {
      const emit = jest.spyOn(app.get(EventEmitter2), 'emit');
      return () =>
        emit.mock.calls
          .filter(([name]) => name === RoomEvents.AUTH_DESKTOP_SIGN_IN)
          .map(([, event]) => event as AuthDesktopSignInEvent);
    };

    it('alerts the other sessions about a new or replaced link', async () => {
      await linkTo(aliceId, 'old-subject');
      const sent = alerts();

      expect((await confirmLink(await toConfirm(alice), alice)).status).toBe(
        200,
      );

      expect(sent()).toMatchObject([
        {
          userId: aliceId,
          exceptSessionId: expect.any(String) as string,
          kind: 'link',
        },
      ]);
    });

    it('says nothing when the link was already there', async () => {
      await linkTo(aliceId, 'alice-at-provider');
      const sent = alerts();
      await confirmLink(await toConfirm(alice), alice);
      expect(sent()).toEqual([]);
    });

    it('alerts about a link made with the password', async () => {
      const sent = alerts();
      const attempt = await back(
        attemptFrom(await post('auth/oidc/start', {})),
      );
      await resolve(attempt);
      const res = await post(
        'auth/oidc/link-existing',
        { flow: attempt.flow, username: 'alice', password },
        { cookie: attempt.cookie },
      );
      expect(res.status).toBe(200);
      expect(sent()).toMatchObject([{ userId: aliceId }]);
    });
  });

  describe('a password reset by email', () => {
    const redeem = async () => {
      const token = randomBytes(32).toString('hex');
      await db.passwordResetToken.create({
        data: {
          userId: aliceId,
          tokenHash: createHash('sha256').update(token).digest('hex'),
          expiresAt: new Date(Date.now() + 60_000),
        },
      });
      const res = await post('auth/reset-password', {
        token,
        newPassword: 'Another456!',
      });
      expect(res.status).toBe(200);
    };

    beforeEach(() => linkTo(aliceId, 'alice-at-provider'));

    it('removes the link while password sign-in is on', async () => {
      await redeem();
      await expect(identities(aliceId)).resolves.toEqual([]);
    });

    it('keeps the link while password sign-in is off', async () => {
      await passwordSignIn(false);
      await redeem();
      await expect(identities(aliceId)).resolves.toHaveLength(1);
    });
  });

  it('unlinking and a sign-in on the same device do not deadlock', async () => {
    const link = await linkTo(aliceId, 'alice-at-provider');
    const deviceId = randomUUID();
    await db.refreshToken.updateMany({
      where: { userId: aliceId },
      data: { deviceId },
    });
    const attempt = await back(attemptFrom(await post('auth/oidc/start', {})));
    // Stops the unlink between its session lock and the link's removal
    const blocker = hold(
      (tx) =>
        tx.$queryRaw`SELECT 1 FROM "UserIdentity" WHERE "id" = ${link.id} FOR SHARE`,
    );
    await blocker.locked;
    let unlinking: ReturnType<typeof unlink>;
    let signingIn: Promise<number>;
    try {
      unlinking = unlink(alice);
      await waitBlocked(1);
      // Replaces the session the unlink is using
      signingIn = request(server())
        .post('/api/auth/oidc/resolve')
        .set('Cookie', attempt.cookie)
        .set('X-Device-Id', deviceId)
        .send({ flow: attempt.flow })
        .then((res) => res.status);
      await waitBlocked(2);
    } finally {
      await blocker.release();
    }
    expect((await unlinking).status).toBe(200);
    expect(await signingIn).toBe(401);
  });

  it.each(['https://Chat.Test', 'https://chat.test:443'])(
    'signs in with the public address saved as %s',
    async (saved) => {
      await linkTo(aliceId, 'alice-at-provider');
      await request(server())
        .patch('/api/instance/oidc')
        .set('Authorization', `Bearer ${owner.accessToken}`)
        .send({ publicUrl: saved })
        .expect(200);
      const attempt = await back(
        attemptFrom(await post('auth/oidc/start', {})),
      );
      expect((await resolve(attempt)).body.status).toBe('signedIn');
      expect(attempt.callback.origin).toBe(publicUrl);
    },
  );

  it('cleans and cuts the label shown for a link', async () => {
    person('alice-at-provider', {
      email: `\u202e${'a'.repeat(5000)}@provider.test`,
    });
    const attempt = await back(attemptFrom(await startLink(alice)));
    expect((await resolve(attempt)).body.label).toBe('a'.repeat(32));
    expect((await confirmLink(attempt, alice)).status).toBe(200);
    await expect(identities(aliceId)).resolves.toMatchObject([
      { label: 'a'.repeat(32) },
    ]);
  });

  it('refuses a password for a new device while password sign-in is off', async () => {
    await passwordSignIn(false);
    const res = await post(
      'auth/desktop/authorize',
      {
        codeChallenge: pkce().challenge,
        codeChallengeMethod: 'S256',
        password,
      },
      { token: alice.accessToken },
    );
    expect(res.status).toBe(403);
    expect(res.body.errorCode).toBe(ErrorCode.PASSWORD_SIGN_IN_OFF);
  });

  describe('the picture of a new account', () => {
    /** Make an account, and wait for the picture it does not wait for. */
    const newAccount = async () => {
      const adopt = jest.spyOn(app.get(OidcPictureService), 'adopt');
      person('newcomer', { picture: `${fake.issuer}/picture` });
      const attempt = await back(
        attemptFrom(await post('auth/oidc/start', {})),
      );
      await resolve(attempt);
      const made = await post(
        'auth/oidc/create',
        { flow: attempt.flow, username: `u-${randomUUID().slice(0, 8)}` },
        { cookie: attempt.cookie },
      );
      expect(made.status).toBe(200);
      await adopt.mock.results[0].value;
      return db.user.findFirstOrThrow({
        where: { identities: { some: { subject: 'newcomer' } } },
        include: { avatarFile: true },
      });
    };

    it('becomes their avatar', async () => {
      fake.picture = PNG;
      const user = await newAccount();
      expect(user.avatarFile).toMatchObject({
        mimeType: 'image/png',
        resourceType: 'USER_AVATAR',
        uploadedById: user.id,
        size: PNG.length,
      });
    });

    it('does not fail the sign-in when it is no image', async () => {
      fake.picture = Buffer.from('<svg xmlns="http://www.w3.org/2000/svg"/>');
      const user = await newAccount();
      expect(user.avatarUrl).toBeNull();
      await expect(db.file.count()).resolves.toBe(0);
    });
  });
});
