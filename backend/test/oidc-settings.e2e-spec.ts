import * as request from 'supertest';
import { ErrorCode } from '@semaphore-chat/shared';
import {
  CapturingLogger,
  createE2eApp,
  E2eApp,
  loginUser,
  registerUser,
  resetDatabase,
  seedInstanceInvite,
} from './helpers/e2e-app';
import { FakeOidcProvider } from './helpers/fake-oidc-provider';
import { DatabaseService } from '@/database/database.service';
import { SecretBox } from '@/oidc/secret-box';
import { OidcClient, OidcProviderError } from '@/oidc/oidc-client';
import { OidcSettingsService } from '@/oidc/oidc-settings.service';
import { providerSetupHash } from '@/oidc/provider-proof';
import { OidcSettingsResponseDto } from '@/oidc/dto/oidc-settings.dto';

/** What these endpoints answer with, errors included. */
type Body = Partial<OidcSettingsResponseDto> & {
  oidc?: unknown;
  message?: string;
  errorCode?: string;
};

/**
 * The owner's provider settings (#287), against real Postgres + Redis and a
 * fake provider in this process.
 */
describe('OIDC settings (e2e)', () => {
  let app: E2eApp;
  let db: DatabaseService;
  let fake: FakeOidcProvider;
  let owner: string;
  let user: string;
  let manager: string;
  let ownerId: string;

  const logger = new CapturingLogger();
  /** Every answer of the suite, to look for the secret in. */
  const answers: string[] = [];
  const environment = { ...process.env };
  const password = 'Password123!';
  const publicUrl = 'https://chat.test';

  const call = async (
    method: 'get' | 'patch' | 'post',
    path: string,
    token?: string,
    body?: object,
  ) => {
    const req = request(app.getHttpServer())[method](`/api/${path}`);
    if (token) req.set('Authorization', `Bearer ${token}`);
    const res = await (body ? req.send(body) : req);
    answers.push(res.text);
    return { status: res.status, body: res.body as Body };
  };
  const save = (body: object) => call('patch', 'instance/oidc', owner, body);
  const read = async (): Promise<Body> =>
    (await call('get', 'instance/oidc', owner)).body;
  const publicSettings = async (): Promise<Body> =>
    (await call('get', 'instance/settings/public')).body;

  const complete = () => ({
    issuerUrl: fake.issuer,
    clientId: fake.clientId,
    clientSecret: fake.clientSecret,
    publicUrl: `${publicUrl}/`,
  });
  /** The settings as saved now, as a sign-in would mark a link. */
  const setupHash = async () =>
    providerSetupHash(
      await db.oidcSettings.findUniqueOrThrow({ where: { id: 1 } }),
      publicUrl,
    );
  /** The owner's link, signed in with the settings as they are now. */
  const link = async () =>
    db.userIdentity.create({
      data: {
        userId: ownerId,
        issuer: fake.issuer,
        subject: 'owner-sub',
        provenWith: await setupHash(),
      },
    });

  beforeAll(async () => {
    process.env.OIDC_ALLOW_INSECURE_HTTP = 'true';
    delete process.env.PUBLIC_APP_URL;
    fake = await FakeOidcProvider.start();
    app = await createE2eApp({ logger });
    db = app.get(DatabaseService);
    await resetDatabase(app);
    await seedInstanceInvite(app);

    ownerId = (await registerUser(app, { username: 'oidc-owner', password }))
      .id;
    await registerUser(app, { username: 'oidc-user', password });
    const managing = await registerUser(app, {
      username: 'oidc-manager',
      password,
    });
    owner = (await loginUser(app, 'oidc-owner', password)).accessToken;
    user = (await loginUser(app, 'oidc-user', password)).accessToken;
    manager = (await loginUser(app, 'oidc-manager', password)).accessToken;

    const role = await db.role.create({
      data: {
        name: 'Settings Manager',
        communityId: null,
        actions: ['READ_INSTANCE_SETTINGS', 'UPDATE_INSTANCE_SETTINGS'],
      },
    });
    await call('post', `roles/instance/${role.id}/assign`, owner, {
      userId: managing.id,
    });
  });

  afterAll(async () => {
    process.env = environment;
    await app.close();
    await fake.stop();
  });

  beforeEach(async () => {
    fake.reset();
    await db.oidcSettings.deleteMany();
    await db.userIdentity.deleteMany();
    await db.instanceSettings.updateMany({ data: { passwordSignIn: true } });
  });

  it('is for owners alone, whatever a role grants', async () => {
    // The role does work: it reads and writes the other instance settings
    await call('get', 'instance/settings', manager).then((r) =>
      expect(r.status).toBe(200),
    );

    for (const [token, status] of [
      [undefined, 401],
      [user, 403],
      [manager, 403],
    ] as const) {
      const results = await Promise.all([
        call('get', 'instance/oidc', token),
        call('patch', 'instance/oidc', token, complete()),
        call('post', 'instance/oidc/check', token, { issuerUrl: fake.issuer }),
      ]);
      expect(results.map((r) => r.status)).toEqual([status, status, status]);
    }
    await expect(db.oidcSettings.count()).resolves.toBe(0);
    expect(fake.requests).toEqual([]);
  });

  it('starts off, and offers nothing to the public', async () => {
    expect(await read()).toMatchObject({
      enabled: false,
      issuerUrl: '',
      scopes: 'openid email profile',
      autoRegister: true,
      hasClientSecret: false,
      redirectUri: null,
      passwordSignIn: true,
      youAreLinked: false,
      youHaveSignedInWithIt: false,
      insecureHttpAllowed: true,
      accountsWithoutPassword: 0,
    });
    expect(await publicSettings()).toMatchObject({
      passwordSignIn: true,
      oidc: null,
    });
    // Reading made no row
    await expect(db.oidcSettings.count()).resolves.toBe(0);
  });

  it('turns on once discovery answers, and keeps the secret', async () => {
    const res = await save({ ...complete(), enabled: true });

    expect(res.status).toBe(200);
    expect(res.body).toMatchObject({
      enabled: true,
      issuer: fake.issuer,
      hasClientSecret: true,
      clientSecretUnreadable: false,
      publicUrl,
      redirectUri: `${publicUrl}/api/auth/oidc/callback`,
    });
    expect((await publicSettings()).oidc).toEqual({
      buttonText: 'Sign in with your provider',
      autoLaunch: false,
      startUrl: `${publicUrl}/#/login`,
    });

    const row = await db.oidcSettings.findUniqueOrThrow({ where: { id: 1 } });
    expect(row.clientSecretEnc).not.toContain(fake.clientSecret);
    expect(row.revision).toBe(1);
    await expect(
      app.get(OidcSettingsService).getProvider(),
    ).resolves.toMatchObject({
      clientSecret: fake.clientSecret,
      revision: 1,
      issuer: fake.issuer,
    });

    await save({ adminClaim: 'chat_role', buttonText: 'Sign in with Test' });
    const after = await save({ adminClaim: '' });
    expect(after.body).toMatchObject({
      adminClaim: null,
      buttonText: 'Sign in with Test',
      hasClientSecret: true,
    });
    await expect(
      db.oidcSettings.findUniqueOrThrow({ where: { id: 1 } }),
    ).resolves.toMatchObject({ revision: 3 });
  });

  it('will not turn on half set up or unreachable', async () => {
    for (const missing of ['issuerUrl', 'clientId', 'clientSecret'] as const) {
      const body: Record<string, unknown> = { ...complete(), enabled: true };
      delete body[missing];
      expect((await save(body)).status).toBe(400);
    }
    const noAddress = { ...complete(), publicUrl: '', enabled: true };
    expect((await save(noAddress)).status).toBe(400);

    fake.metadata = { issuer: 'https://somebody-else.test' };
    const res = await save({ ...complete(), enabled: true });
    expect(res.status).toBe(400);
    expect(res.body).toMatchObject({
      errorCode: ErrorCode.OIDC_PROVIDER_FAILED,
      message: expect.stringContaining('somebody-else.test') as string,
    });
    await expect(read()).resolves.toMatchObject({ enabled: false });
  });

  it('uses PUBLIC_APP_URL over the saved address', async () => {
    process.env.PUBLIC_APP_URL = 'https://from-env.test/';
    try {
      const res = await save({ ...complete(), enabled: true });
      expect(res.body).toMatchObject({
        publicUrlFromEnvironment: true,
        redirectUri: 'https://from-env.test/api/auth/oidc/callback',
      });
    } finally {
      delete process.env.PUBLIC_APP_URL;
    }
  });

  // T10
  it('wants the secret again for a new issuer', async () => {
    await save(complete());
    const before = await db.oidcSettings.findUniqueOrThrow({
      where: { id: 1 },
    });

    const res = await save({ issuerUrl: 'https://thief.test' });

    expect(res.status).toBe(400);
    expect(res.body.message).toContain('client secret again');
    await expect(
      db.oidcSettings.findUniqueOrThrow({ where: { id: 1 } }),
    ).resolves.toEqual(before);
    // The same address is not a new one, and with the secret a new one is fine
    expect((await save({ issuerUrl: fake.issuer })).status).toBe(200);
    const moved = await save({
      issuerUrl: 'https://new.test',
      clientSecret: 'another',
    });
    expect(moved.body).toMatchObject({
      issuerUrl: 'https://new.test',
      issuer: null,
    });
  });

  it('checks a provider without sending it anything secret', async () => {
    await save(complete());

    const res = await call('post', 'instance/oidc/check', owner, {});

    expect(res.body).toEqual({
      ok: true,
      issuer: fake.issuer,
      tokenEndpointAuthMethod: 'client_secret_basic',
      hasUserInfo: true,
      reportsAuthTime: true,
      signingAlgorithms: ['RS256'],
    });
    expect(fake.requests).toEqual(['GET /.well-known/openid-configuration']);

    // T8
    const metadata = await call('post', 'instance/oidc/check', owner, {
      issuerUrl: 'http://169.254.169.254',
    });
    expect(metadata.body).toEqual({
      ok: false,
      error: expect.stringContaining('Refusing to connect') as string,
    });
  });

  it('says when the stored secret can no longer be read', async () => {
    await save({ ...complete(), enabled: true });
    await db.oidcSettings.update({
      where: { id: 1 },
      data: {
        clientSecretEnc: new SecretBox('an older JWT_SECRET').seal('old'),
      },
    });

    await expect(read()).resolves.toMatchObject({
      hasClientSecret: false,
      clientSecretUnreadable: true,
      enabled: true,
    });
    expect((await publicSettings()).oidc).toBeNull();
    expect((await save({ enabled: true })).status).toBe(400);

    const res = await save({ clientSecret: fake.clientSecret });
    expect(res.body).toMatchObject({ hasClientSecret: true });
    expect((await publicSettings()).oidc).not.toBeNull();
  });

  it('refuses a save over settings that changed meanwhile', async () => {
    await save(complete());
    fake.misbehaviour = { delayMs: 500 };

    const slow = save({ enabled: true });
    const started = slow.then((r) => r);
    const deadline = Date.now() + 5000;
    while (fake.requests.length === 0 && Date.now() < deadline) {
      await new Promise((done) => setTimeout(done, 10));
    }
    expect((await save({ autoLaunch: true })).status).toBe(200);

    expect((await started).status).toBe(409);
    await expect(read()).resolves.toMatchObject({
      enabled: false,
      autoLaunch: true,
    });
  });

  // D11, T12
  describe('turning password sign-in off', () => {
    const passwordsOn = async () =>
      (await db.instanceSettings.findFirstOrThrow()).passwordSignIn;

    it('needs the provider on', async () => {
      await save(complete());
      await link();

      const res = await save({ passwordSignIn: false });

      expect(res.status).toBe(400);
      expect(res.body.errorCode).toBe(ErrorCode.OIDC_OFF);
      await expect(passwordsOn()).resolves.toBe(true);
    });

    it('needs the owner doing it to be linked', async () => {
      await save({ ...complete(), enabled: true });
      // Somebody else's link does not count
      const other = await db.user.findUniqueOrThrow({
        where: { username: 'oidc-user' },
      });
      await db.userIdentity.create({
        data: { userId: other.id, issuer: fake.issuer, subject: 'user-sub' },
      });

      const res = await save({ passwordSignIn: false, autoLaunch: true });

      expect(res.status).toBe(400);
      expect(res.body.message).toContain('Link your own account');
      await expect(passwordsOn()).resolves.toBe(true);
      // Nothing of a refused save is kept
      await expect(read()).resolves.toMatchObject({ autoLaunch: false });
    });

    it.each([
      ['client id', { clientId: 'another-client' }],
      ['client secret', { clientSecret: 'wrong-secret' }],
      ['scope', { scopes: 'openid email' }],
      ['public address', { publicUrl: 'https://elsewhere.test' }],
    ])('needs a new sign-in after the %s changed', async (_what, change) => {
      await save({ ...complete(), enabled: true });
      await link();
      expect((await save(change)).status).toBe(200);
      await expect(read()).resolves.toMatchObject({
        youAreLinked: true,
        youHaveSignedInWithIt: false,
      });

      const res = await save({ passwordSignIn: false });

      expect(res.status).toBe(400);
      expect(res.body.message).toBe(
        'Sign in once with your provider first, then turn passwords off.',
      );
      await expect(passwordsOn()).resolves.toBe(true);
    });

    it('refuses a change and turning off in one save', async () => {
      await save({ ...complete(), enabled: true });
      await link();

      const res = await save({
        passwordSignIn: false,
        clientSecret: 'wrong-secret',
      });

      expect(res.status).toBe(400);
      await expect(passwordsOn()).resolves.toBe(true);
      await expect(read()).resolves.toMatchObject({
        youHaveSignedInWithIt: true,
      });
    });

    it('asks before changing the provider while passwords are off', async () => {
      await save({ ...complete(), enabled: true });
      await link();
      await save({ passwordSignIn: false });

      for (const change of [
        { clientId: 'another-client' },
        { clientSecret: 'wrong-secret' },
        { scopes: 'openid email' },
        { publicUrl: 'https://elsewhere.test' },
      ]) {
        const res = await save(change);
        expect(res.status).toBe(400);
        expect(res.body.message).toContain('Confirm the change');
      }
      await expect(read()).resolves.toMatchObject({
        clientId: fake.clientId,
        youHaveSignedInWithIt: true,
      });

      const res = await save({
        clientSecret: 'wrong-secret',
        confirmProviderChange: true,
      });
      expect(res.status).toBe(200);
    });

    it('works then, and is not undone by the other switches', async () => {
      await save({ ...complete(), enabled: true });
      await link();

      const res = await save({ passwordSignIn: false });

      expect(res.body).toMatchObject({
        passwordSignIn: false,
        youAreLinked: true,
      });
      expect((await publicSettings()).passwordSignIn).toBe(false);
      expect((await save({ buttonText: 'Still on' })).status).toBe(200);
      expect((await save({ enabled: false })).status).toBe(400);
      const moved = await save({
        issuerUrl: `${fake.issuer}/other`,
        clientSecret: fake.clientSecret,
        confirmProviderChange: true,
      });
      expect(moved.status).toBe(400);
      await expect(read()).resolves.toMatchObject({
        enabled: true,
        issuer: fake.issuer,
        passwordSignIn: false,
      });

      expect(
        (await save({ passwordSignIn: true, enabled: false })).status,
      ).toBe(200);
      await expect(passwordsOn()).resolves.toBe(true);
    });
  });

  it('keeps passwords on when the stored secret cannot be read', async () => {
    await save({ ...complete(), enabled: true });
    await link();
    await db.oidcSettings.update({
      where: { id: 1 },
      data: { clientSecretEnc: new SecretBox('older').seal('old') },
    });

    const res = await save({ passwordSignIn: false });

    expect(res.status).toBe(400);
    expect((await publicSettings()).passwordSignIn).toBe(true);
  });

  it('keeps passwords on when the provider does not answer', async () => {
    await save({ ...complete(), enabled: true });
    await link();
    jest
      .spyOn(app.get(OidcClient), 'inspect')
      .mockRejectedValueOnce(new OidcProviderError('down'));

    const res = await save({ passwordSignIn: false });

    expect(res.status).toBe(400);
    expect(res.body.errorCode).toBe(ErrorCode.OIDC_PROVIDER_FAILED);
    expect((await publicSettings()).passwordSignIn).toBe(true);
  });

  it('never puts the secret in an answer or a log', async () => {
    // Refused requests that carried it, too
    await save({ clientSecret: fake.clientSecret, enabled: 'yes' });
    await save({ clientSecret: fake.clientSecret, nonsense: 1 });
    await save({ clientSecret: fake.clientSecret, scopes: 'email' });
    await save({ ...complete(), enabled: true });
    await read();

    expect(answers.length).toBeGreaterThan(20);
    for (const text of [...answers, logger.dump()]) {
      expect(text).not.toContain(fake.clientSecret);
      expect(text).not.toContain('clientSecretEnc');
    }
  });
});
