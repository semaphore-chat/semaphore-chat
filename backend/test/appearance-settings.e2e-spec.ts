import * as request from 'supertest';
import { DatabaseService } from '@/database/database.service';
import {
  createE2eApp,
  resetDatabase,
  seedInstanceInvite,
  registerUser,
  loginUser,
  E2eApp,
} from './helpers/e2e-app';

/**
 * GET/PATCH /api/appearance-settings against the real database, for the
 * `loadRemoteContent` switch: on for a new user, a partial PATCH turns it off
 * and leaves the other fields alone, and a non-boolean is refused.
 */
describe('Appearance settings: loadRemoteContent (e2e)', () => {
  let app: E2eApp;
  let token: string;

  const get = () =>
    request(app.getHttpServer())
      .get('/api/appearance-settings')
      .set('Authorization', `Bearer ${token}`);
  const patch = (body: Record<string, unknown>) =>
    request(app.getHttpServer())
      .patch('/api/appearance-settings')
      .set('Authorization', `Bearer ${token}`)
      .send(body);

  beforeAll(async () => {
    app = await createE2eApp();
    await resetDatabase(app);
    await seedInstanceInvite(app);
    await registerUser(app, { username: 'rcs-user', password: 'Password123!' });
    token = (await loginUser(app, 'rcs-user', 'Password123!')).accessToken;
  });

  afterAll(async () => {
    await app.close();
  });

  it('is on for a new user', async () => {
    const res = await get().expect(200);
    expect(res.body).toMatchObject({ loadRemoteContent: true });
  });

  it('a PATCH of only loadRemoteContent turns it off and keeps the rest', async () => {
    const before = (await get().expect(200)).body as Record<string, unknown>;
    const res = await patch({ loadRemoteContent: false }).expect(200);
    expect(res.body).toMatchObject({
      loadRemoteContent: false,
      themeMode: before.themeMode,
      baseColor: before.baseColor,
      newDesign: before.newDesign,
    });
    expect((await get().expect(200)).body).toMatchObject({
      loadRemoteContent: false,
    });
  });

  it('refuses a non-boolean', async () => {
    await patch({ loadRemoteContent: 'no' }).expect(400);
    expect((await get().expect(200)).body).toMatchObject({
      loadRemoteContent: false,
    });
  });
});

/** The new design is the default: for an account with no row, and for one whose row was made without saying. */
describe('Appearance settings: newDesign default (e2e)', () => {
  let app: E2eApp;
  let token: string;
  let userId: string;

  const get = () =>
    request(app.getHttpServer())
      .get('/api/appearance-settings')
      .set('Authorization', `Bearer ${token}`);
  const patch = (body: Record<string, unknown>) =>
    request(app.getHttpServer())
      .patch('/api/appearance-settings')
      .set('Authorization', `Bearer ${token}`)
      .send(body);
  const rows = () => app.get(DatabaseService).userAppearanceSettings;

  beforeAll(async () => {
    app = await createE2eApp();
    await resetDatabase(app);
    await seedInstanceInvite(app);
    await registerUser(app, { username: 'nd-user', password: 'Password123!' });
    token = (await loginUser(app, 'nd-user', 'Password123!')).accessToken;
    userId = (
      await app
        .get(DatabaseService)
        .user.findFirstOrThrow({ where: { username: 'nd-user' } })
    ).id;
  });

  afterAll(async () => {
    await app.close();
  });

  beforeEach(async () => {
    await rows().deleteMany({ where: { userId } });
  });

  it('is on for an account with no row', async () => {
    expect((await get().expect(200)).body).toMatchObject({ newDesign: true });
  });

  it('is on for a row a first PATCH of something else creates', async () => {
    const res = await patch({ intensity: 'vibrant' }).expect(200);
    expect(res.body).toMatchObject({ newDesign: true });
  });

  it('is on for a row inserted with the column left to its default', async () => {
    await app.get(DatabaseService).$executeRaw`
      INSERT INTO "UserAppearanceSettings" ("id", "userId", "updatedAt")
      VALUES ('nd-raw', ${userId}, NOW())`;
    expect((await get().expect(200)).body).toMatchObject({ newDesign: true });
  });

  it('stays off once turned off', async () => {
    await patch({ newDesign: false }).expect(200);
    expect((await get().expect(200)).body).toMatchObject({ newDesign: false });
  });
});
