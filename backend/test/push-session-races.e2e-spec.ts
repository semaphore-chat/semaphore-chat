import * as request from 'supertest';
import { Prisma } from '@prisma/client';
import { createHash, randomBytes, randomUUID } from 'crypto';
import { promises as dnsPromises } from 'dns';
import {
  createE2eApp,
  resetDatabase,
  seedInstanceInvite,
  E2eApp,
  E2E_INVITE_CODE,
} from './helpers/e2e-app';
import {
  AuthAttemptLimiter,
  LOGIN_FAILURE_LIMIT,
} from '@/auth/auth-attempt-limiter.service';
import { AuthService } from '@/auth/auth.service';
import { DatabaseService } from '@/database/database.service';

/**
 * Subscribing to push while the session ends or rotates, on real Postgres:
 * each test holds a transaction open so the two overlap the same way every
 * time.
 */
describe('Push subscriptions and sessions: races (e2e)', () => {
  let app: E2eApp;
  let db: DatabaseService;

  const creds = {
    username: 'e2e-push-race',
    password: 'Password123!',
    email: 'e2e-push-race@test.local',
  };
  const http = () => request(app.getHttpServer());

  interface Session {
    accessToken: string;
    sessionId: string;
    deviceId: string;
  }

  async function signIn(deviceId: string = randomUUID()): Promise<Session> {
    const res = await http()
      .post('/api/auth/login')
      .set('User-Agent', 'e2e-browser')
      .set('X-Device-Id', deviceId)
      .send({ username: creds.username, password: creds.password })
      .expect(200);
    const { accessToken } = res.body as { accessToken: string };
    const { sid } = JSON.parse(
      Buffer.from(accessToken.split('.')[1], 'base64url').toString(),
    ) as { sid: string };
    return { accessToken, sessionId: sid, deviceId };
  }

  const newEndpoint = () =>
    `https://fcm.googleapis.com/fcm/send/${randomUUID()}`;

  const subscribe = (session: Session, endpoint: string) =>
    http()
      .post('/api/push/subscribe')
      .set('Authorization', `Bearer ${session.accessToken}`)
      .send({ endpoint, keys: { p256dh: 'p256dh-key', auth: 'auth-key' } })
      .then((res) => res.status);

  const rowsAt = (endpoint: string) =>
    db.pushSubscription.count({ where: { endpoint } });

  /** Whether a statement like this one is waiting for a lock, within 10 s. */
  async function blocked(like: string): Promise<boolean> {
    for (let i = 0; i < 400; i++) {
      const [{ n }] = await db.$queryRaw<{ n: bigint }[]>`
        SELECT count(*) AS n FROM pg_stat_activity
        WHERE wait_event_type = 'Lock' AND query ILIKE ${like}`;
      if (Number(n) > 0) return true;
      await new Promise((resolve) => setTimeout(resolve, 25));
    }
    return false;
  }

  /** Run `work` in a transaction that stays open until `release`. */
  async function held(
    work: (tx: Prisma.TransactionClient) => Promise<unknown>,
    { rollBack = false } = {},
  ): Promise<{ release: () => Promise<void> }> {
    let open!: () => void;
    let ready!: () => void;
    const gate = new Promise<void>((resolve) => (open = resolve));
    const done = new Promise<void>((resolve) => (ready = resolve));
    const transaction = db.$transaction(
      async (tx) => {
        await work(tx);
        ready();
        await gate;
        if (rollBack) throw new Error('rolled back');
      },
      { timeout: 30000 },
    );
    const settled = rollBack ? transaction.catch(() => undefined) : transaction;
    await Promise.race([done, settled]);
    return {
      release: async () => {
        open();
        await settled;
      },
    };
  }

  /**
   * Subscribe, stopped between its session check and its write (by holding
   * the endpoint's unique key), and end the session meanwhile.
   */
  async function endWhileSubscribing(
    session: Session,
    end: () => Promise<unknown>,
  ) {
    const { id: userId } = await db.user.findFirstOrThrow({
      where: { username: creds.username },
    });
    const endpoint = newEndpoint();
    const blocker = await held(
      (tx) =>
        tx.pushSubscription.create({ data: { userId, endpoint, keys: {} } }),
      { rollBack: true },
    );
    const subscribed = subscribe(session, endpoint);
    expect(await blocked('%INSERT%PushSubscription%')).toBe(true);

    const ended = end();
    // Either it finishes while the subscribe is open, or it waits for it
    await Promise.race([ended, blocked('%DELETE%RefreshToken%')]);
    await blocker.release();
    await subscribed;
    await ended;

    expect(
      await db.refreshToken.count({ where: { familyId: session.sessionId } }),
    ).toBe(0);
    expect(await rowsAt(endpoint)).toBe(0);
  }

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
  });

  it('leaves no subscription when a sign-in on the same device replaces the session', async () => {
    const session = await signIn();

    await endWhileSubscribing(session, () => signIn(session.deviceId));
  }, 30000);

  it('leaves no subscription when the token family is invalidated', async () => {
    const session = await signIn();

    await endWhileSubscribing(session, () =>
      app.get(AuthService).invalidateTokenFamily(session.sessionId),
    );
  }, 30000);

  it.each([
    ['consumed', false],
    ['deleted', true],
  ])(
    'accepts a subscription while a rotation leaves the old token %s',
    async (_name, deleteOld) => {
      const session = await signIn();
      const old = await db.refreshToken.findFirstOrThrow({
        where: { familyId: session.sessionId },
      });
      const rotation = await held(async (tx) => {
        if (deleteOld) {
          await tx.refreshToken.delete({ where: { id: old.id } });
        } else {
          await tx.refreshToken.update({
            where: { id: old.id },
            data: { consumed: true, consumedAt: new Date() },
          });
        }
        await tx.refreshToken.create({
          data: { ...old, id: randomUUID() },
        });
      });
      const endpoint = newEndpoint();
      const subscribed = subscribe(session, endpoint);
      expect(await blocked('%FROM "RefreshToken"%FOR SHARE%')).toBe(true);

      await rotation.release();

      expect(await subscribed).toBe(201);
      expect(await rowsAt(endpoint)).toBe(1);
    },
    30000,
  );

  it('keeps a subscription that moves to a live session during the clean-up', async () => {
    const ending = await signIn();
    const live = await signIn();
    const endpoint = newEndpoint();
    expect(await subscribe(ending, endpoint)).toBe(201);
    await db.refreshToken.updateMany({
      where: { familyId: ending.sessionId },
      data: { expiresAt: new Date(Date.now() - 1000) },
    });
    const move = await held((tx) =>
      tx.pushSubscription.update({
        where: { endpoint },
        data: { sessionId: live.sessionId },
      }),
    );
    const cleaned = app.get(AuthService).cleanExpiredTokens();
    expect(await blocked('%DELETE FROM "PushSubscription"%')).toBe(true);

    await move.release();
    await cleaned;

    expect(await rowsAt(endpoint)).toBe(1);
  }, 30000);

  it('removes subscriptions with no session when a session is revoked, and in the clean-up of a signed-out user', async () => {
    const revoked = await signIn();
    const other = await signIn();
    const old = newEndpoint();
    const current = newEndpoint();
    await subscribe(revoked, old);
    await subscribe(other, current);
    await db.pushSubscription.update({
      where: { endpoint: old },
      data: { sessionId: null },
    });

    await http()
      .delete(`/api/auth/sessions/${revoked.sessionId}`)
      .set('Authorization', `Bearer ${other.accessToken}`)
      .expect(200);

    expect(await rowsAt(old)).toBe(0);
    expect(await rowsAt(current)).toBe(1);

    await db.pushSubscription.updateMany({ data: { sessionId: null } });
    await app.get(AuthService).cleanExpiredTokens();
    expect(await rowsAt(current)).toBe(1);
    await db.refreshToken.deleteMany();
    await app.get(AuthService).cleanExpiredTokens();
    expect(await rowsAt(current)).toBe(0);
  });

  it('checks no more than the limit of passwords sent at once', async () => {
    const limiter = app.get<AuthAttemptLimiter>(
      AuthAttemptLimiter,
    ) as unknown as { enabled: boolean };
    const session = await signIn();
    limiter.enabled = true;
    try {
      const statuses = await Promise.all(
        Array.from({ length: LOGIN_FAILURE_LIMIT * 4 }, () =>
          http()
            .post('/api/auth/desktop/authorize')
            .set('Authorization', `Bearer ${session.accessToken}`)
            .send({
              codeChallenge: createHash('sha256')
                .update(randomBytes(32))
                .digest('base64url'),
              codeChallengeMethod: 'S256',
              password: 'nope',
            })
            .then((res) => res.status),
        ),
      );
      expect(statuses.filter((s) => s === 403)).toHaveLength(
        LOGIN_FAILURE_LIMIT,
      );
      expect(statuses.filter((s) => s === 429)).toHaveLength(
        LOGIN_FAILURE_LIMIT * 3,
      );
    } finally {
      limiter.enabled = false;
    }
  }, 30000);
});
