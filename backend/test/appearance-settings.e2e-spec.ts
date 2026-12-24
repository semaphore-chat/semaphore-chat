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

/**
 * `newDesign` left the API in 0.16.0. Its column stays until 0.17.0 (`@ignore` in the Prisma schema), so
 * rows must still be created and updated, and old clients that send it must not be refused.
 */
describe('Appearance settings: the retired newDesign column (e2e)', () => {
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

  const column = async () =>
    (
      await app.get(DatabaseService).$queryRaw<{ newDesign: boolean }[]>`
        SELECT "newDesign" FROM "UserAppearanceSettings" WHERE "userId" = ${userId}`
    ).map((row) => row.newDesign);

  it('creates a row on the first GET, the column at its default', async () => {
    const res = await get().expect(200);
    expect(res.body).not.toHaveProperty('newDesign');
    expect(await column()).toEqual([true]);
  });

  it('creates a row on a first PATCH, the column at its default', async () => {
    const res = await patch({ intensity: 'vibrant' }).expect(200);
    expect(res.body).toMatchObject({ intensity: 'vibrant' });
    expect(res.body).not.toHaveProperty('newDesign');
    expect(await column()).toEqual([true]);
  });

  it.each([
    ['no row', false],
    ['a row', true],
  ])(
    'ignores newDesign from an old client and saves the rest (%s)',
    async (_, hasRow) => {
      if (hasRow) await get().expect(200);

      const res = await patch({
        newDesign: false,
        themeMode: 'light',
        accentColor: 'rose',
      }).expect(200);

      expect(res.body).toMatchObject({
        themeMode: 'light',
        accentColor: 'rose',
      });
      expect(res.body).not.toHaveProperty('newDesign');
      expect((await get().expect(200)).body).toMatchObject({
        themeMode: 'light',
        accentColor: 'rose',
      });
      expect(await column()).toEqual([true]);
    },
  );

  it('accepts a PATCH of only newDesign and changes nothing', async () => {
    const before = (await get().expect(200)).body as Record<string, unknown>;
    const res = await patch({ newDesign: false }).expect(200);
    expect(res.body).toEqual(before);
    expect(await column()).toEqual([true]);
  });

  it('reads and updates a row that had it turned off, leaving the column alone', async () => {
    await app.get(DatabaseService).$executeRaw`
      INSERT INTO "UserAppearanceSettings" ("id", "userId", "newDesign", "updatedAt")
      VALUES ('nd-raw', ${userId}, false, NOW())`;

    expect((await get().expect(200)).body).not.toHaveProperty('newDesign');
    await patch({ matchSystem: true }).expect(200);
    expect((await get().expect(200)).body).toMatchObject({
      id: 'nd-raw',
      matchSystem: true,
    });
    expect(await column()).toEqual([false]);
  });
});
