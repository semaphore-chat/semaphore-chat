import { createHash, randomBytes, randomUUID } from 'crypto';
import * as request from 'supertest';
import type Redis from 'ioredis';
import { ConfigService } from '@nestjs/config';
import { ErrorCode, ServerEvents } from '@semaphore-chat/shared';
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
import { AuthAttemptLimiter } from '@/auth/auth-attempt-limiter.service';
import { PasswordResetService } from '@/auth/password-reset.service';
import { DatabaseService } from '@/database/database.service';
import { REDIS_CLIENT } from '@/redis/redis.constants';
import { WebsocketService } from '@/websocket/websocket.service';

interface Link {
  id: string;
  secret: string;
  userCode: string;
  serverUrl: string | null;
  expiresInSeconds: number;
}

interface Claim {
  code: string;
  digits: string;
  expiresInSeconds: number;
}

const password = 'Password123!';
const webUa =
  'Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 Chrome/120.0.0.0';
const phoneUa = 'SemaphoreChat-Android/0.19.0';

const pkce = () => {
  const verifier = randomBytes(32).toString('base64url');
  const challenge = createHash('sha256').update(verifier).digest('base64url');
  return { verifier, challenge };
};

type Proof = object;

/** The requests of both devices, against whichever backend is named. */
function calls(app: () => E2eApp) {
  const server = () => app().getHttpServer();
  const as = (test: request.Test, who: LoginResult) =>
    test.set('Authorization', `Bearer ${who.accessToken}`);
  return {
    start: (who: LoginResult, proof: Proof = { password }) =>
      as(request(server()).post('/api/auth/device-link'), who).send(proof),
    status: (who: LoginResult, id: string) =>
      as(request(server()).get(`/api/auth/device-link/${id}`), who),
    approve: (who: LoginResult, id: string) =>
      as(request(server()).post(`/api/auth/device-link/${id}/approve`), who),
    refuse: (who: LoginResult, id: string) =>
      as(request(server()).delete(`/api/auth/device-link/${id}`), who),
    /** A native phone app. */
    claim: (body: object, challenge: string) =>
      request(server())
        .post('/api/auth/device-link/claim')
        .set('User-Agent', phoneUa)
        .set('X-Client-Type', 'mobile-native')
        .set('X-Device-Id', randomUUID())
        .set('X-Device-Name', 'Pixel%208')
        .send({ ...body, codeChallenge: challenge }),
    poll: (code: string, codeVerifier: string) =>
      request(server())
        .post('/api/auth/device-link/poll')
        .send({ code, codeVerifier }),
    redeem: (code: string, codeVerifier: string) =>
      request(server())
        .post('/api/auth/desktop/token')
        .set('User-Agent', phoneUa)
        .set('X-Client-Type', 'mobile-native')
        .set('X-Device-Id', randomUUID())
        .set('X-Device-Name', 'Pixel%208')
        .send({ code, codeVerifier }),
  };
}

/**
 * Signing in with a code shown by a signed-in device, against real Postgres +
 * Redis.
 */
describe('Sign-in with a code (e2e)', () => {
  let app: E2eApp;
  /** A second backend copy on the same database and Redis. */
  let other: E2eApp;
  let db: DatabaseService;
  let redis: Redis;
  let fake: FakeOidcProvider;
  let owner: LoginResult;
  let alice: LoginResult;
  let aliceId: string;
  const logger = new CapturingLogger();
  const environment = { ...process.env };

  const api = calls(() => app);
  const there = calls(() => other);

  const linkKeys = () => redis.keys('auth:device-*');
  const sessionCount = () =>
    db.refreshToken.count({ where: { userId: aliceId, consumed: false } });

  const newLink = async (who: LoginResult = alice) =>
    (await api.start(who).expect(200)).body as Link;
  /** A link a phone has claimed. */
  const claimed = async (who: LoginResult = alice) => {
    const link = await newLink(who);
    const phone = pkce();
    const claim = (
      await api.claim({ secret: link.secret }, phone.challenge).expect(200)
    ).body as Claim;
    return { link, phone, claim };
  };
  const pollStatus = async (code: string, verifier: string) =>
    ((await api.poll(code, verifier).expect(200)).body as { status: string })
      .status;

  beforeAll(async () => {
    process.env.OIDC_ALLOW_INSECURE_HTTP = 'true';
    delete process.env.PUBLIC_APP_URL;
    fake = await FakeOidcProvider.start();
    app = await createE2eApp({ logger });
    other = await createE2eApp({ logger });
    db = app.get(DatabaseService);
    redis = app.get<Redis>(REDIS_CLIENT);
  });

  afterAll(async () => {
    process.env = environment;
    await other.close();
    await app.close();
    await fake.stop();
  });

  beforeEach(async () => {
    jest.restoreAllMocks();
    fake.reset();
    await resetDatabase(app);
    await redis.flushdb();
    await seedInstanceInvite(app);
    await registerUser(app, { username: 'owner', password });
    aliceId = (await registerUser(app, { username: 'alice', password })).id;
    owner = await loginUser(app, 'owner', password);
    alice = await loginUser(app, 'alice', password);
  });

  it('is offered by default, and an admin can switch it off', async () => {
    const offered = async () =>
      (
        (
          await request(app.getHttpServer())
            .get('/api/instance/settings/public')
            .expect(200)
        ).body as { deviceLinkSignIn: boolean }
      ).deviceLinkSignIn;
    expect(await offered()).toBe(true);

    await request(app.getHttpServer())
      .patch('/api/instance/settings')
      .set('Authorization', `Bearer ${owner.accessToken}`)
      .send({ deviceLinkSignIn: false })
      .expect(200);

    expect(await offered()).toBe(false);
    const res = await api.start(alice).expect(403);
    expect(res.body).toMatchObject({ errorCode: ErrorCode.DEVICE_LINK_OFF });
    await expect(linkKeys()).resolves.toEqual([]);
  });

  it('signs an app in by the secret, start to finish', async () => {
    const sendExcept = jest.spyOn(
      app.get(WebsocketService),
      'sendToRoomExcept',
    );
    const link = await newLink();
    expect(link.secret).toMatch(/^[A-Za-z0-9_-]{43}$/);
    expect(link.userCode).toMatch(/^[BCDFGHJKLMNPQRSTVWXZ]{8}$/);
    expect(link.serverUrl).toBeNull();
    expect(link.expiresInSeconds).toBe(300);
    expect((await api.status(alice, link.id).expect(200)).body).toMatchObject({
      status: 'waiting',
      device: null,
      digits: null,
    });

    const phone = pkce();
    const res = await api
      .claim({ secret: link.secret }, phone.challenge)
      .expect(200);
    const claim = res.body as Claim;
    expect(claim.code).toMatch(/^[A-Za-z0-9_-]{43}$/);
    expect(claim.digits).toMatch(/^\d{6}$/);
    // Nothing about whose code it was
    expect(Object.keys(res.body as object).sort()).toEqual([
      'code',
      'digits',
      'expiresInSeconds',
    ]);
    expect(res.text).not.toContain('alice');
    expect(await pollStatus(claim.code, phone.verifier)).toBe('waiting');
    // Not approved yet: nothing to redeem
    await api.redeem(claim.code, phone.verifier).expect(401);
    expect((await api.status(alice, link.id).expect(200)).body).toMatchObject({
      status: 'scanned',
      device: { name: 'Pixel 8', clientType: 'mobile-native' },
      digits: claim.digits,
    });

    await api.approve(alice, link.id).expect(204);
    expect(await pollStatus(claim.code, phone.verifier)).toBe('approved');
    expect((await api.status(alice, link.id).expect(200)).body).toMatchObject({
      status: 'approved',
    });

    const tokens = await api.redeem(claim.code, phone.verifier).expect(200);
    expect(tokens.body).toMatchObject({
      accessToken: expect.any(String) as string,
      refreshToken: expect.any(String) as string,
    });
    expect(getSetCookies(tokens)).toEqual([]);
    expect((await api.status(alice, link.id).expect(200)).body).toMatchObject({
      status: 'done',
    });
    await api.redeem(claim.code, phone.verifier).expect(401);
    expect(await pollStatus(claim.code, phone.verifier)).toBe('expired');

    const sessions = await request(app.getHttpServer())
      .get('/api/auth/sessions')
      .set('Authorization', `Bearer ${alice.accessToken}`)
      .expect(200);
    expect(
      (sessions.body as { deviceName: string }[]).map((s) => s.deviceName),
    ).toContain('Pixel 8');
    // Every other session hears of it, not the one that approved
    const sid = (
      JSON.parse(
        Buffer.from(alice.accessToken.split('.')[1], 'base64url').toString(),
      ) as { sid: string }
    ).sid;
    expect(sendExcept).toHaveBeenCalledWith(
      expect.stringContaining(aliceId),
      expect.stringContaining(sid),
      ServerEvents.DESKTOP_SIGN_IN,
      expect.anything(),
    );
  });

  it('signs a web page in by the typed letters, with cookies', async () => {
    const link = await newLink();
    const phone = pkce();
    const web = (path: string) =>
      request(app.getHttpServer())
        .post(path)
        .set('User-Agent', webUa)
        .set('Origin', 'https://chat.test');
    const typed = `${link.userCode.slice(0, 4)}-${link.userCode.slice(4)}`;
    const claim = (
      await web('/api/auth/device-link/claim')
        .send({
          userCode: ` ${typed.toLowerCase()} `,
          codeChallenge: phone.challenge,
        })
        .expect(200)
    ).body as Claim;
    expect((await api.status(alice, link.id).expect(200)).body).toMatchObject({
      device: { name: 'Chrome on Linux', clientType: 'web' },
    });
    await api.approve(alice, link.id).expect(204);

    const res = await web('/api/auth/desktop/token')
      .send({ code: claim.code, codeVerifier: phone.verifier })
      .expect(200);
    expect(res.body).not.toHaveProperty('refreshToken');
    expect(getSetCookies(res).join()).toContain('refresh_token=');
  });

  it("gives the server's public address when it knows one", async () => {
    await db.oidcSettings.upsert({
      where: { id: 1 },
      create: { id: 1, publicUrl: 'https://chat.test' },
      update: { publicUrl: 'https://chat.test' },
    });
    expect((await newLink()).serverUrl).toBe('https://chat.test');
  });

  it('keeps each step for as long as it may take', async () => {
    const ttlOf = async (pattern: string) => {
      const [key] = await redis.keys(pattern);
      return redis.ttl(key);
    };
    const link = await newLink();
    for (const pattern of [
      `auth:device-link:${link.id}`,
      'auth:device-link-by:*',
      'auth:device-link-of:*',
    ]) {
      expect(await ttlOf(pattern)).toBeGreaterThan(295);
    }
    const phone = pkce();
    await api.claim({ secret: link.secret }, phone.challenge).expect(200);
    for (const pattern of [
      `auth:device-link:${link.id}`,
      'auth:device-link-of:*',
      'auth:device-login-grant:*',
    ]) {
      const ttl = await ttlOf(pattern);
      expect(ttl).toBeGreaterThan(115);
      expect(ttl).toBeLessThanOrEqual(120);
    }
    // The used markers last as long as the code would have
    const markers = await redis.keys('auth:device-link-by:*');
    expect(markers).toHaveLength(2);
    for (const key of markers) {
      await expect(redis.get(key)).resolves.toBe('used');
      expect(await redis.ttl(key)).toBeGreaterThan(295);
    }
    await api.approve(alice, link.id).expect(204);
    for (const pattern of [
      `auth:device-link:${link.id}`,
      'auth:device-login-grant:*',
    ]) {
      const ttl = await ttlOf(pattern);
      expect(ttl).toBeGreaterThan(55);
      expect(ttl).toBeLessThanOrEqual(60);
    }
    // No key holds the secret or the letters
    const keys = (await linkKeys()).join();
    expect(keys).not.toContain(link.secret);
    expect(keys).not.toContain(link.userCode);
  });

  it('lets exactly one of twenty claims at once win', async () => {
    const link = await newLink();
    const results = await Promise.all(
      Array.from({ length: 20 }, (_, i) =>
        (i % 2 ? api : there).claim(
          i % 4 < 2 ? { secret: link.secret } : { userCode: link.userCode },
          pkce().challenge,
        ),
      ),
    );

    const statuses = results.map((r) => r.status).sort();
    expect(statuses).toEqual([200, ...Array<number>(19).fill(409)]);
    for (const res of results.filter((r) => r.status === 409)) {
      expect(res.body).toMatchObject({
        errorCode: ErrorCode.DEVICE_LINK_USED,
      });
    }
    await expect(redis.keys('auth:device-login-grant:*')).resolves.toHaveLength(
      1,
    );
  });

  it('ends refused when approve and refuse come at once', async () => {
    for (let round = 0; round < 8; round++) {
      const { link, phone, claim } = await claimed();
      const [approved, refused] = await Promise.all(
        round % 2
          ? [api.approve(alice, link.id), there.refuse(alice, link.id)]
          : [
              there.refuse(alice, link.id),
              api.approve(alice, link.id),
            ].reverse(),
      );
      // Refusing takes an approval back; refused first, there is no link left
      expect(refused.status).toBe(204);
      expect([204, 404]).toContain(approved.status);
      expect(await pollStatus(claim.code, phone.verifier)).toBe('refused');
      await api.redeem(claim.code, phone.verifier).expect(401);
    }
  });

  it('works across two backend copies', async () => {
    const link = await newLink();
    const phone = pkce();
    const claim = (
      await there.claim({ secret: link.secret }, phone.challenge).expect(200)
    ).body as Claim;
    await api.approve(alice, link.id).expect(204);
    expect(
      (await there.poll(claim.code, phone.verifier).expect(200)).body,
    ).toEqual({ status: 'approved' });
    await there.redeem(claim.code, phone.verifier).expect(200);
    expect((await api.status(alice, link.id).expect(200)).body).toMatchObject({
      status: 'done',
    });
  });

  it('takes an approval back until the new device has redeemed it', async () => {
    const { link, phone, claim } = await claimed();
    await api.approve(alice, link.id).expect(204);
    const before = await sessionCount();

    await api.refuse(alice, link.id).expect(204);

    expect(await pollStatus(claim.code, phone.verifier)).toBe('refused');
    await api.redeem(claim.code, phone.verifier).expect(401);
    await expect(sessionCount()).resolves.toBe(before);
    await api.status(alice, link.id).expect(404);
  });

  it('cannot take back an approval that was redeemed', async () => {
    const { link, phone, claim } = await claimed();
    await api.approve(alice, link.id).expect(204);
    await api.redeem(claim.code, phone.verifier).expect(200);

    await api.refuse(alice, link.id).expect(409);
    expect((await api.status(alice, link.id).expect(200)).body).toMatchObject({
      status: 'done',
    });
  });

  it('lets one of redeem and taking it back at once win', async () => {
    for (let round = 0; round < 6; round++) {
      await redis.flushdb();
      const { link, phone, claim } = await claimed();
      await api.approve(alice, link.id).expect(204);
      const [redeemed, refused] = await Promise.all([
        api.redeem(claim.code, phone.verifier),
        there.refuse(alice, link.id),
      ]);
      expect([`${redeemed.status}/${refused.status}`]).toEqual([
        expect.stringMatching(/^(200\/409|401\/204)$/),
      ]);
    }
  });

  it('names the new session as the approved device, whatever redeems', async () => {
    const { link, phone, claim } = await claimed();
    await api.approve(alice, link.id).expect(204);
    // A browser's request for the code a phone app claimed
    await request(app.getHttpServer())
      .post('/api/auth/desktop/token')
      .set('User-Agent', webUa)
      .send({ code: claim.code, codeVerifier: phone.verifier })
      .expect(200);

    const session = await db.refreshToken.findFirst({
      where: { userId: aliceId },
      orderBy: { createdAt: 'desc' },
    });
    expect(session).toMatchObject({
      deviceName: 'Pixel 8',
      clientType: 'mobile-native',
    });
  });

  it('leaves an approved code alone when the session makes a new one', async () => {
    const { link, phone, claim } = await claimed();
    await api.approve(alice, link.id).expect(204);

    await newLink();

    expect(await pollStatus(claim.code, phone.verifier)).toBe('approved');
    await api.redeem(claim.code, phone.verifier).expect(200);
    expect((await api.status(alice, link.id).expect(200)).body).toMatchObject({
      status: 'done',
    });
  });

  it('polls only code sign-ins, not an approved app', async () => {
    const app_ = pkce();
    const { code } = (
      await request(app.getHttpServer())
        .post('/api/auth/desktop/authorize')
        .set('Authorization', `Bearer ${alice.accessToken}`)
        .send({
          codeChallenge: app_.challenge,
          codeChallengeMethod: 'S256',
          password,
        })
        .expect(200)
    ).body as { code: string };

    expect(await pollStatus(code, app_.verifier)).toBe('expired');
  });

  it('keeps one open code however many are asked for at once', async () => {
    const results = await Promise.all(
      Array.from({ length: 12 }, (_, i) => (i % 2 ? api : there).start(alice)),
    );

    expect(results.map((r) => r.status)).toEqual(Array<number>(12).fill(200));
    await expect(redis.keys('auth:device-link:*')).resolves.toHaveLength(1);
    await expect(redis.keys('auth:device-link-by:*')).resolves.toHaveLength(2);
  });

  it('leaves nothing to approve when a claim and a refusal cross', async () => {
    for (let round = 0; round < 8; round++) {
      await redis.flushdb();
      const link = await newLink();
      const phone = pkce();
      const [claim, refused] = await Promise.all([
        api.claim({ secret: link.secret }, phone.challenge),
        there.refuse(alice, link.id),
      ]);
      expect(refused.status).toBe(204);
      if (claim.status === 200) {
        const { code } = claim.body as Claim;
        expect(await pollStatus(code, phone.verifier)).toBe('refused');
      } else {
        expect(claim.status).toBe(404);
      }
      await api.approve(alice, link.id).expect(404);
    }
  });

  // What was allowed when it was approved can be finished (auth-clients.md)
  it('lets an approved code be redeemed just after being switched off', async () => {
    const { link, phone, claim } = await claimed();
    await api.approve(alice, link.id).expect(204);
    await db.instanceSettings.updateMany({
      data: { deviceLinkSignIn: false },
    });
    await api.redeem(claim.code, phone.verifier).expect(200);
  });

  it('lets a code started with a password be finished once passwords are off', async () => {
    const link = await newLink();
    await db.instanceSettings.updateMany({ data: { passwordSignIn: false } });
    const phone = pkce();
    const { code } = (
      await api.claim({ secret: link.secret }, phone.challenge).expect(200)
    ).body as Claim;
    await api.approve(alice, link.id).expect(204);
    await api.redeem(code, phone.verifier).expect(200);
  });

  describe('the optional notes of the two devices', () => {
    const deviceNote = 'device-note_0123456789';
    const approvalNote = 'approval-note_9876543210';

    const grantValue = async () => {
      const [key] = await redis.keys('auth:device-login-grant:*');
      return redis.get(key);
    };
    const statusOf = async (id: string, who: LoginResult = alice) =>
      (await api.status(who, id).expect(200)).body as Record<string, unknown>;
    const pollBody = async (code: string, verifier: string) =>
      (await api.poll(code, verifier).expect(200)).body as object;
    /** A link claimed with the device's note. */
    const noted = async () => {
      const link = await newLink();
      const phone = pkce();
      const res = await api
        .claim({ secret: link.secret, deviceNote }, phone.challenge)
        .expect(200);
      expect(res.text).not.toContain(deviceNote);
      return { link, phone, claim: res.body as Claim };
    };
    const approveNoted = (id: string) =>
      api.approve(alice, id).send({ approvalNote }).expect(204);

    it('is what the public settings say it passes on', async () => {
      const res = await request(app.getHttpServer())
        .get('/api/instance/settings/public')
        .expect(200);
      expect(res.body).toMatchObject({ deviceLinkNotes: true });
    });

    it('passes each to the other side only, and only from its step', async () => {
      const sendExcept = jest.spyOn(
        app.get(WebsocketService),
        'sendToRoomExcept',
      );
      const { link, phone, claim } = await noted();

      expect(await statusOf(link.id)).toMatchObject({ deviceNote });
      const stranger = await loginUser(app, 'alice', password);
      expect(
        (await api.status(stranger, link.id).expect(404)).text,
      ).not.toContain(deviceNote);
      // Not approved yet, and never the device's own note
      expect(await pollBody(claim.code, phone.verifier)).toEqual({
        status: 'waiting',
      });

      await approveNoted(link.id);
      expect(await pollBody(claim.code, phone.verifier)).toEqual({
        status: 'approved',
        approvalNote,
      });
      expect(await pollBody(claim.code, pkce().verifier)).toEqual({
        status: 'expired',
      });
      expect(await statusOf(link.id)).not.toHaveProperty('approvalNote');

      const tokens = await api.redeem(claim.code, phone.verifier).expect(200);
      expect(tokens.text).not.toContain(approvalNote);
      // Used: both are gone
      expect(await pollBody(claim.code, phone.verifier)).toEqual({
        status: 'expired',
      });
      expect(await statusOf(link.id)).not.toHaveProperty('deviceNote');
      for (const key of await linkKeys()) {
        const value = (await redis.get(key))!;
        expect(value).not.toContain(deviceNote);
        expect(value).not.toContain(approvalNote);
      }
      const sessions = await request(app.getHttpServer())
        .get('/api/auth/sessions')
        .set('Authorization', `Bearer ${alice.accessToken}`)
        .expect(200);
      expect(sendExcept).toHaveBeenCalled();
      for (const text of [
        sessions.text,
        JSON.stringify(sendExcept.mock.calls),
      ]) {
        expect(text).not.toContain(deviceNote);
        expect(text).not.toContain(approvalNote);
      }
    });

    it('keeps the first note of each when a second one comes', async () => {
      const { link, phone, claim } = await noted();
      await api
        .claim(
          { secret: link.secret, deviceNote: 'another-device' },
          pkce().challenge,
        )
        .expect(409);
      expect(await statusOf(link.id)).toMatchObject({ deviceNote });

      await approveNoted(link.id);
      await api
        .approve(alice, link.id)
        .send({ approvalNote: 'another-approval' });
      expect(await pollBody(claim.code, phone.verifier)).toEqual({
        status: 'approved',
        approvalNote,
      });
    });

    it('leaves both out when the devices send none', async () => {
      const { link, phone, claim } = await claimed();
      expect(await statusOf(link.id)).not.toHaveProperty('deviceNote');
      await api
        .approve(alice, link.id)
        .send({ approvalNote: null })
        .expect(204);
      expect(await pollBody(claim.code, phone.verifier)).toEqual({
        status: 'approved',
      });
      expect(await grantValue()).not.toContain('approvalNote');
    });

    it('drops both when the approval is taken back', async () => {
      const { link, phone, claim } = await noted();
      await approveNoted(link.id);
      await api.refuse(alice, link.id).expect(204);
      expect(await pollBody(claim.code, phone.verifier)).toEqual({
        status: 'refused',
      });
      expect(await grantValue()).not.toContain(approvalNote);
      await expect(redis.keys('auth:device-link:*')).resolves.toEqual([]);
    });

    it('drops both when the code expires', async () => {
      const { link, phone, claim } = await noted();
      await approveNoted(link.id);
      for (const key of await linkKeys()) await redis.pexpire(key, 0);
      await api.status(alice, link.id).expect(404);
      expect(await pollBody(claim.code, phone.verifier)).toEqual({
        status: 'expired',
      });
      await expect(linkKeys()).resolves.toEqual([]);
    });

    it('takes 4096 base64url characters', async () => {
      const long = 'A-_9'.repeat(1024);
      const link = await newLink();
      const phone = pkce();
      const claim = (
        await api
          .claim({ secret: link.secret, deviceNote: long }, phone.challenge)
          .expect(200)
      ).body as Claim;
      expect(await statusOf(link.id)).toMatchObject({ deviceNote: long });
      await api
        .approve(alice, link.id)
        .send({ approvalNote: long })
        .expect(204);
      expect(await pollBody(claim.code, phone.verifier)).toEqual({
        status: 'approved',
        approvalNote: long,
      });
    });

    it.each([
      ['one too long', 'a'.repeat(4097)],
      ['empty', ''],
      ['padded base64', 'abc='],
      ['plain base64', 'a+b/c'],
      ['a space', 'a b'],
      ['a line end', 'abc\n'],
      ['not ASCII', 'ab\u00e9'],
      ['a number', 7],
      ['an array', ['abc']],
    ])('refuses a note that is %s', async (_name, note) => {
      const link = await newLink();
      const { challenge } = pkce();
      await api
        .claim({ secret: link.secret, deviceNote: note }, challenge)
        .expect(400);
      expect(await statusOf(link.id)).toMatchObject({ status: 'waiting' });

      await api.claim({ secret: link.secret }, challenge).expect(200);
      await api
        .approve(alice, link.id)
        .send({ approvalNote: note })
        .expect(400);
      expect(await statusOf(link.id)).toMatchObject({ status: 'scanned' });
      expect(await grantValue()).not.toContain('approvalNote');
    });
  });

  describe('refuses, issuing nothing', () => {
    it('a wrong password', async () => {
      await api.start(alice, { password: 'not-it' }).expect(403);
      await api.start(alice, {}).expect(400);
      await expect(linkKeys()).resolves.toEqual([]);
    });

    it('the cookie without the bearer header', async () => {
      const { link } = await claimed();
      const cookie = `access_token=${alice.accessToken}; ${alice.refreshCookie}`;
      const server = () => request(app.getHttpServer());
      const before = await linkKeys();

      await server()
        .post('/api/auth/device-link')
        .set('Cookie', cookie)
        .send({ password })
        .expect(401);
      await server()
        .get(`/api/auth/device-link/${link.id}`)
        .set('Cookie', cookie)
        .expect(401);
      await server()
        .post(`/api/auth/device-link/${link.id}/approve`)
        .set('Cookie', cookie)
        .expect(401);
      await server()
        .delete(`/api/auth/device-link/${link.id}`)
        .set('Cookie', cookie)
        .expect(401);

      expect((await linkKeys()).sort()).toEqual(before.sort());
      expect((await api.status(alice, link.id).expect(200)).body).toMatchObject(
        { status: 'scanned' },
      );
    });

    it('a wrong verifier', async () => {
      const { link, phone, claim } = await claimed();
      await api.approve(alice, link.id).expect(204);
      const before = await sessionCount();
      expect(await pollStatus(claim.code, pkce().verifier)).toBe('expired');
      await api.redeem(claim.code, pkce().verifier).expect(401);
      // And the code is spent
      await api.redeem(claim.code, phone.verifier).expect(401);
      await expect(sessionCount()).resolves.toBe(before);
    });

    it.each([
      ["someone else's link", () => loginUser(app, 'owner', password)],
      [
        'another session of the same user',
        () => loginUser(app, 'alice', password),
      ],
    ])('%s', async (_name, stranger) => {
      const { link, phone, claim } = await claimed();
      const who = await stranger();
      await api.status(who, link.id).expect(404);
      await api.approve(who, link.id).expect(404);
      await api.refuse(who, link.id).expect(404);
      expect(await pollStatus(claim.code, phone.verifier)).toBe('waiting');
    });

    it('an expired code', async () => {
      const link = await newLink();
      const { link: scanned, phone, claim } = await claimed(owner);
      // As Redis does when their time is up
      for (const key of await linkKeys()) await redis.pexpire(key, 0);

      const res = await api
        .claim({ secret: link.secret }, pkce().challenge)
        .expect(404);
      expect(res.body).toMatchObject({
        errorCode: ErrorCode.DEVICE_LINK_EXPIRED,
      });
      await api.status(alice, link.id).expect(404);
      await api.approve(owner, scanned.id).expect(404);
      expect(await pollStatus(claim.code, phone.verifier)).toBe('expired');
      await api.redeem(claim.code, phone.verifier).expect(401);
      await expect(linkKeys()).resolves.toEqual([]);
    });

    it('a used code', async () => {
      const { link } = await claimed();
      for (const body of [
        { secret: link.secret },
        { userCode: link.userCode },
      ]) {
        const res = await api.claim(body, pkce().challenge).expect(409);
        expect(res.body).toMatchObject({
          errorCode: ErrorCode.DEVICE_LINK_USED,
        });
      }
      await api.approve(alice, link.id).expect(204);
      await api.approve(alice, link.id).expect(409);
      await expect(
        redis.keys('auth:device-login-grant:*'),
      ).resolves.toHaveLength(1);
    });

    it('an approval before any device claimed', async () => {
      const link = await newLink();
      await api.approve(alice, link.id).expect(409);
      await expect(redis.keys('auth:device-login-grant:*')).resolves.toEqual(
        [],
      );
    });

    it('a code a newer one replaced', async () => {
      const { link, phone, claim } = await claimed();
      const unclaimed = await newLink();
      expect(await pollStatus(claim.code, phone.verifier)).toBe('refused');
      await api.approve(alice, link.id).expect(404);
      await newLink();
      await api
        .claim({ secret: unclaimed.secret }, pkce().challenge)
        .expect(404);
      await api
        .claim({ userCode: unclaimed.userCode }, pkce().challenge)
        .expect(404);
    });

    it('a code that was closed or refused', async () => {
      const link = await newLink();
      await api.refuse(alice, link.id).expect(204);
      await api.claim({ secret: link.secret }, pkce().challenge).expect(404);
      await expect(linkKeys()).resolves.toEqual([]);

      const next = await claimed();
      await api.refuse(alice, next.link.id).expect(204);
      expect(await pollStatus(next.claim.code, next.phone.verifier)).toBe(
        'refused',
      );
      await api.redeem(next.claim.code, next.phone.verifier).expect(401);
      await api.approve(alice, next.link.id).expect(404);
    });

    it('a claim with both forms, neither, or a bad challenge', async () => {
      const link = await newLink();
      const { challenge } = pkce();
      await api
        .claim({ secret: link.secret, userCode: link.userCode }, challenge)
        .expect(400);
      await api.claim({}, challenge).expect(400);
      await api.claim({ secret: null }, challenge).expect(400);
      await api.claim({ secret: link.secret }, 'short').expect(400);
      expect((await api.status(alice, link.id).expect(200)).body).toMatchObject(
        { status: 'waiting' },
      );
    });

    it('a claim and an approval once switched off', async () => {
      const unclaimed = await newLink(owner);
      const { link, phone, claim } = await claimed();
      await db.instanceSettings.updateMany({
        data: { deviceLinkSignIn: false },
      });

      for (const res of [
        await api.claim({ secret: unclaimed.secret }, pkce().challenge),
        await api.approve(alice, link.id),
      ]) {
        expect(res.status).toBe(403);
        expect(res.body).toMatchObject({
          errorCode: ErrorCode.DEVICE_LINK_OFF,
        });
      }
      expect(await pollStatus(claim.code, phone.verifier)).toBe('waiting');
      await api.redeem(claim.code, phone.verifier).expect(401);
    });

    const halfway: [string, () => Promise<unknown>][] = [
      [
        'the user is banned',
        () =>
          db.user.update({ where: { id: aliceId }, data: { banned: true } }),
      ],
      [
        'the password is reset',
        async () => {
          const token = randomBytes(32).toString('hex');
          await db.passwordResetToken.create({
            data: {
              userId: aliceId,
              tokenHash: createHash('sha256').update(token).digest('hex'),
              expiresAt: new Date(Date.now() + 60_000),
            },
          });
          await app
            .get(PasswordResetService)
            .resetPassword(token, 'Another-password-1');
        },
      ],
      [
        'the approver signs out',
        () =>
          request(app.getHttpServer())
            .post('/api/auth/logout')
            .set('Authorization', `Bearer ${alice.accessToken}`)
            .set('Cookie', alice.refreshCookie)
            .expect(201),
      ],
    ];

    it.each(halfway)('an approval after %s', async (_name, happen) => {
      const { link, phone, claim } = await claimed();
      await happen();
      await api.approve(alice, link.id).expect(401);
      expect(await pollStatus(claim.code, phone.verifier)).toBe('waiting');
      await api.redeem(claim.code, phone.verifier).expect(401);
    });

    it.each(halfway)(
      'a redeem when, after approval, %s',
      async (_name, happen) => {
        const { link, phone, claim } = await claimed();
        await api.approve(alice, link.id).expect(204);
        await happen();
        const before = await sessionCount();
        await api.redeem(claim.code, phone.verifier).expect(401);
        await expect(sessionCount()).resolves.toBe(before);
      },
    );
  });

  describe('with a provider instead of the password', () => {
    beforeEach(async () => {
      await request(app.getHttpServer())
        .patch('/api/instance/oidc')
        .set('Authorization', `Bearer ${owner.accessToken}`)
        .send({
          enabled: true,
          issuerUrl: fake.issuer,
          clientId: fake.clientId,
          clientSecret: fake.clientSecret,
          publicUrl: 'https://chat.test',
        })
        .expect(200);
      fake.reset();
      fake.claims = { sub: 'alice-there', email: 'alice@provider.test' };
      await db.userIdentity.create({
        data: { userId: aliceId, issuer: fake.issuer, subject: 'alice-there' },
      });
      await db.instanceSettings.updateMany({ data: { passwordSignIn: false } });
    });

    /** Finish the provider's part of a started attempt, as the browser. */
    const finish = async (started: request.Response) => {
      const { flow, url } = started.body as { flow: string; url: string };
      const cookie = getSetCookies(started)
        .find((c) => c.includes('oidc-'))!
        .split(';')[0];
      const callback = fake.authorize(url);
      await request(app.getHttpServer())
        .get(`${callback.pathname}${callback.search}`)
        .set('Cookie', cookie)
        .expect(302);
      await request(app.getHttpServer())
        .post('/api/auth/oidc/resolve')
        .set('Cookie', cookie)
        .send({ flow })
        .expect(200);
      return flow;
    };
    /** A finished `confirm` attempt for `nonce`. */
    const confirmed = async (nonce: string, confirmFor?: string) =>
      finish(
        await request(app.getHttpServer())
          .post('/api/auth/oidc/start-linked')
          .set('Authorization', `Bearer ${alice.accessToken}`)
          .send({ purpose: 'confirm', codeChallenge: nonce, confirmFor })
          .expect(200),
      );

    it.each([
      ['no purpose named', undefined],
      ['one made to approve an app', 'approveApp'],
    ])('makes no code from a proof: %s', async (_name, confirmFor) => {
      const nonce = pkce().challenge;
      const flow = await confirmed(nonce, confirmFor);

      const res = await api
        .start(alice, { oidcFlow: flow, proofNonce: nonce })
        .expect(400);

      expect(res.body).toMatchObject({
        errorCode: ErrorCode.OIDC_FLOW_EXPIRED,
      });
      await expect(redis.keys('auth:device-link*')).resolves.toEqual([]);
    });

    it('makes no code from a sign-in', async () => {
      const nonce = pkce().challenge;
      const started = await request(app.getHttpServer())
        .post('/api/auth/oidc/start')
        .send({ codeChallenge: nonce })
        .expect(200);
      const { flow, url } = started.body as { flow: string; url: string };
      const cookie = getSetCookies(started)
        .find((c) => c.includes('oidc-'))!
        .split(';')[0];
      const callback = fake.authorize(url);
      await request(app.getHttpServer())
        .get(`${callback.pathname}${callback.search}`)
        .set('Cookie', cookie)
        .expect(302);
      const signedIn = await request(app.getHttpServer())
        .post('/api/auth/oidc/resolve')
        .set('Cookie', cookie)
        .send({ flow })
        .expect(200);
      const browser = {
        ...alice,
        accessToken: (signedIn.body as { accessToken: string }).accessToken,
      };

      await api
        .start(browser, { oidcFlow: flow, proofNonce: nonce })
        .expect(400);
      await expect(redis.keys('auth:device-link*')).resolves.toEqual([]);
    });

    it('refuses a password', async () => {
      const res = await api.start(alice).expect(403);
      expect(res.body).toMatchObject({
        errorCode: ErrorCode.PASSWORD_SIGN_IN_OFF,
      });
      await expect(redis.keys('auth:device-link*')).resolves.toEqual([]);
    });

    it('takes a provider proof, once, for its own nonce', async () => {
      const nonce = pkce().challenge;
      const flow = await confirmed(nonce, 'makeCode');

      await api
        .start(alice, { oidcFlow: flow, proofNonce: pkce().challenge })
        .expect(400);
      await api.start(alice, { oidcFlow: flow }).expect(400);
      await api
        .start(alice, { oidcFlow: flow, proofNonce: nonce, password })
        .expect(400);
      await expect(redis.keys('auth:device-link*')).resolves.toEqual([]);

      await api.start(alice, { oidcFlow: flow, proofNonce: nonce }).expect(200);
      const again = await api
        .start(alice, { oidcFlow: flow, proofNonce: nonce })
        .expect(400);
      expect(again.body).toMatchObject({
        errorCode: ErrorCode.OIDC_FLOW_EXPIRED,
      });
    });
  });

  it('logs no secret, code, letters or digits', async () => {
    logger.clear();
    const link = await newLink();
    const phone = pkce();
    const deviceNote = 'logged-device-note';
    const approvalNote = 'logged-approval-note';
    const claim = (
      await api
        .claim({ secret: link.secret, deviceNote }, phone.challenge)
        .expect(200)
    ).body as Claim;
    await api.claim({ secret: link.secret }, pkce().challenge).expect(409);
    await api.claim({ userCode: 'BBBBBBBB' }, pkce().challenge).expect(404);
    await api.approve(alice, link.id).send({ approvalNote }).expect(204);
    await api.poll(claim.code, phone.verifier).expect(200);
    await api.redeem(claim.code, pkce().verifier).expect(401);

    const logged = logger.dump();
    // Something was logged, so there is something to look through
    expect(logged).toContain('wrong verifier');
    for (const secret of [
      link.secret,
      link.userCode,
      claim.code,
      claim.digits,
      phone.verifier,
      deviceNote,
      approvalNote,
    ]) {
      expect(logged).not.toContain(secret);
    }
  });
});

/**
 * The limit on wrong codes from one address. Its own app: the counters are off
 * under NODE_ENV=test, so this one gets them on.
 */
describe('Sign-in with a code: wrong guesses (e2e)', () => {
  let app: E2eApp;
  let redis: Redis;
  const api = calls(() => app);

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
    await resetDatabase(app);
    await redis.flushdb();
    await seedInstanceInvite(app);
    await registerUser(app, { username: 'alice', password });
  });

  afterAll(async () => {
    await app.close();
  });

  it('refuses typed letters after ten failures, and never the secret', async () => {
    const alice = await loginUser(app, 'alice', password);
    const link = async () => (await api.start(alice).expect(200)).body as Link;
    // Successful claims don't count
    for (let i = 0; i < 3; i++) {
      const { secret } = await link();
      await api.claim({ secret }, pkce().challenge).expect(200);
    }
    const last = await link();

    const guesses = await Promise.all(
      Array.from({ length: 15 }, () =>
        api.claim({ userCode: 'BBBBBBBB' }, pkce().challenge),
      ),
    );

    expect(guesses.filter((r) => r.status === 404)).toHaveLength(10);
    expect(guesses.filter((r) => r.status === 429)).toHaveLength(5);
    // Wrong secrets count for nothing, and the right one still works
    await redis.del(...(await redis.keys('device-link-claim-fail:*')));
    for (let i = 0; i < 10; i++) {
      await api
        .claim({ secret: pkce().challenge }, pkce().challenge)
        .expect(404);
    }
    await expect(redis.keys('device-link-claim-fail:*')).resolves.toEqual([]);
    await api.claim({ userCode: 'BBBBBBBB' }, pkce().challenge).expect(404);
    await api.claim({ secret: last.secret }, pkce().challenge).expect(200);
    await expect(redis.keys('auth:device-login-grant:*')).resolves.toHaveLength(
      4,
    );
  });
});
