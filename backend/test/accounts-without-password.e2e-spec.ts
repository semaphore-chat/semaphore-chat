import { createHash } from 'crypto';
import * as request from 'supertest';
import { ErrorCode } from '@semaphore-chat/shared';
import {
  createE2eApp,
  resetDatabase,
  seedInstanceInvite,
  loginUser,
  registerUser,
  E2eApp,
  E2E_INVITE_CODE,
} from './helpers/e2e-app';
import { lockHarness } from './helpers/lock-harness';
import { AuthService } from '@/auth/auth.service';
import { DatabaseService } from '@/database/database.service';
import { MailerService } from '@/mailer/mailer.service';
import { UserEntity } from '@/user/dto/user-response.dto';
import { UserService } from '@/user/user.service';

/**
 * Accounts without a password, and a server with password sign-in off
 * (#287), against real Postgres + Redis. No provider yet: the account is made
 * the way a provider sign-in will make it (UserService.createAccount).
 */
describe('Accounts without a password (e2e)', () => {
  let app: E2eApp;
  let db: DatabaseService;
  let identityId: string;
  let ssoUserId: string;

  const sendReset = jest.fn().mockResolvedValue(undefined);
  const owner = {
    username: 'e2e-nopw-owner',
    password: 'Password123!',
    email: 'e2e-nopw-owner@test.local',
  };
  const sso = {
    username: 'e2e-nopw-sso',
    email: 'e2e-nopw-sso@test.local',
  };

  const server = () => app.getHttpServer();
  const login = (username: string, password = 'Password123!') =>
    request(server()).post('/api/auth/login').send({ username, password });
  const setPasswordSignIn = (passwordSignIn: boolean) =>
    db.instanceSettings.updateMany({ data: { passwordSignIn } });
  const ssoEntity = async () =>
    new UserEntity(
      await db.user.findUniqueOrThrow({ where: { id: ssoUserId } }),
    );
  const ssoSignIn = async () =>
    app
      .get(AuthService)
      .issueLoginTokens(await ssoEntity(), {}, { identityId });

  beforeAll(async () => {
    app = await createE2eApp({
      overrides: (builder) =>
        builder
          .overrideProvider(MailerService)
          .useValue({ isEnabled: true, sendPasswordResetEmail: sendReset }),
    });
    await resetDatabase(app);
    await seedInstanceInvite(app);
    db = app.get(DatabaseService);
    await registerUser(app, owner);

    const user = await app.get(UserService).createAccount({
      username: 'E2E-NoPw-SSO',
      displayName: 'Single Sign On',
      email: sso.email,
      hashedPassword: null,
      invite: await app.get(UserService).getInvite(E2E_INVITE_CODE),
      identity: { issuer: 'https://id.test', subject: 'sub-1' },
    });
    ssoUserId = user.id;
    identityId = (
      await db.userIdentity.findUniqueOrThrow({
        where: {
          issuer_subject: { issuer: 'https://id.test', subject: 'sub-1' },
        },
      })
    ).id;
  });

  afterEach(async () => {
    await setPasswordSignIn(true);
  });

  afterAll(async () => {
    await app.close();
  });

  it('creates the account with its link, and never as owner', async () => {
    // Even as the first account of an instance, on an invite
    await db.instanceInvite.create({ data: { code: 'empty-instance' } });
    const count = jest.spyOn(db.user, 'count').mockResolvedValueOnce(0);
    const user = await app.get(UserService).createAccount({
      username: 'e2e-nopw-first',
      displayName: 'First',
      hashedPassword: null,
      invite: await app.get(UserService).getInvite('empty-instance'),
      identity: { issuer: 'https://id.test', subject: 'sub-first' },
    });
    count.mockRestore();

    expect(user.role).toBe('USER');
    expect(user.hashedPassword).toBeNull();
    await expect(
      db.userIdentity.count({ where: { userId: user.id } }),
    ).resolves.toBe(1);
  });

  it('answers a sign-in like a wrong password', async () => {
    const wrong = await login(owner.username, 'not-it').expect(401);
    const res = await login(sso.username).expect(401);
    expect(res.body).toEqual(wrong.body);
  });

  it('cannot approve an app sign-in with a password', async () => {
    const { accessToken } = await ssoSignIn();
    const res = await request(server())
      .post('/api/auth/desktop/authorize')
      .set('Authorization', `Bearer ${accessToken}`)
      .send({
        codeChallenge: createHash('sha256').update('v').digest('base64url'),
        codeChallengeMethod: 'S256',
        password: 'anything',
      })
      .expect(403);
    expect(res.body).toMatchObject({ errorCode: ErrorCode.NO_PASSWORD });
  });

  it('gets no password reset email', async () => {
    sendReset.mockClear();
    await request(server())
      .post('/api/auth/forgot-password')
      .send({ email: sso.email })
      .expect(200);
    expect(sendReset).not.toHaveBeenCalled();
    await expect(
      db.passwordResetToken.count({ where: { userId: ssoUserId } }),
    ).resolves.toBe(0);
  });

  it('with password sign-in off, refuses every sign-in, sign-up and reset', async () => {
    await setPasswordSignIn(false);
    sendReset.mockClear();

    const off = { errorCode: ErrorCode.PASSWORD_SIGN_IN_OFF };
    const right = await login(owner.username).expect(403);
    expect(right.body).toMatchObject(off);
    for (const name of [sso.username, 'nobody-at-all']) {
      const res = await login(name).expect(403);
      expect(res.body).toEqual(right.body);
    }
    const signUp = await request(server())
      .post('/api/users')
      .send({
        code: E2E_INVITE_CODE,
        username: 'e2e-nopw-new',
        password: 'Password123!',
      })
      .expect(403);
    expect(signUp.body).toMatchObject(off);
    await request(server())
      .post('/api/auth/forgot-password')
      .send({ email: owner.email })
      .expect(200);
    expect(sendReset).not.toHaveBeenCalled();
  });

  it('shows the switch in the settings, which the settings endpoint cannot turn', async () => {
    const { accessToken } = await loginUser(
      app,
      owner.username,
      owner.password,
    );
    const res = await request(server())
      .patch('/api/instance/settings')
      .set('Authorization', `Bearer ${accessToken}`)
      .send({ passwordSignIn: false })
      .expect(200);
    expect(res.body).toMatchObject({ passwordSignIn: true });
  });

  it('refuses a provider sign-in whose link is removed meanwhile', async () => {
    const { hold, waitBlocked } = lockHarness(() => db);
    const link = await db.userIdentity.create({
      data: { userId: ssoUserId, issuer: 'https://other', subject: 'x' },
    });
    const sessions = () =>
      db.refreshToken.count({ where: { userId: ssoUserId } });
    const before = await sessions();
    const user = await ssoEntity();

    // The removal has deleted the row but not committed
    const removal = hold((tx) =>
      tx.userIdentity.delete({ where: { id: link.id } }),
    );
    await removal.locked;
    const signIn = app
      .get(AuthService)
      .issueLoginTokens(user, {}, { identityId: link.id })
      .then(
        () => 'signed in',
        (error: Error) => error.constructor.name,
      );
    await waitBlocked(1);
    await removal.release();

    await expect(signIn).resolves.toBe('UnauthorizedException');
    await expect(sessions()).resolves.toBe(before);
  });

  it('signs in with the password an admin sets', async () => {
    const admin = await loginUser(app, owner.username, owner.password);
    const res = await request(server())
      .patch(`/api/users/admin/${ssoUserId}/password`)
      .set('Authorization', `Bearer ${admin.accessToken}`)
      .send({ password: 'Given-by-admin-1' })
      .expect(200);
    expect(res.body).toMatchObject({ hasPassword: true });
    expect(res.body).not.toHaveProperty('hashedPassword');

    await login(sso.username, 'Given-by-admin-1').expect(200);
  });
});
