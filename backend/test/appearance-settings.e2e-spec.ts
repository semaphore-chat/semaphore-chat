import { readdirSync, readFileSync } from 'fs';
import { join } from 'path';
import * as bcrypt from 'bcrypt';
import { Client } from 'pg';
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

const NONE = {
  darkTheme: null,
  lightTheme: null,
  customDark: null,
  customLight: null,
};
const NEW_ACCOUNT = { darkTheme: 'blue-hour', lightTheme: 'fresh-paint' };
/** `older` of the themes used here, from design/themes.json. */
const BLUE_HOUR = {
  baseColor: '#5cb8ff',
  accentColor: 'cyan',
  intensity: 'vibrant',
};
const FRESH_PAINT = {
  baseColor: '#1f7ae0',
  accentColor: 'blue',
  intensity: 'vibrant',
};
const LOOK = { base: '#101010', accent: '#ff8800', tint: 4, shade: 'deep' };

type Body = Record<string, unknown>;

const api = (app: E2eApp, token: string) => ({
  get: async () =>
    (
      await request(app.getHttpServer())
        .get('/api/appearance-settings')
        .set('Authorization', `Bearer ${token}`)
        .expect(200)
    ).body as Body,
  patch: (body: Body) =>
    request(app.getHttpServer())
      .patch('/api/appearance-settings')
      .set('Authorization', `Bearer ${token}`)
      .send(body),
});

describe('Appearance settings: themes (e2e)', () => {
  let app: E2eApp;
  let userId: string;
  let token: string;
  let get: () => Promise<Body>;
  let patch: (body: Body) => request.Test;
  const rows = () => app.get(DatabaseService).userAppearanceSettings;
  const row = () => rows().findUniqueOrThrow({ where: { userId } });
  const saved = async (body: Body) =>
    (await patch(body).expect(200)).body as Body;

  beforeAll(async () => {
    app = await createE2eApp();
    await resetDatabase(app);
    await seedInstanceInvite(app);
    userId = (
      await registerUser(app, {
        username: 'theme-user',
        password: 'Password123!',
      })
    ).id;
    token = (await loginUser(app, 'theme-user', 'Password123!')).accessToken;
    ({ get, patch } = api(app, token));
  });

  afterAll(async () => {
    await app.close();
  });

  /** The row registration makes: the new-account themes over the defaults. */
  beforeEach(async () => {
    await rows().deleteMany({ where: { userId } });
    await rows().create({ data: { userId, ...NEW_ACCOUNT } });
  });

  it('a registered account starts on Blue Hour and Fresh Paint', async () => {
    await rows().deleteMany({ where: { userId } });
    const id = (
      await registerUser(app, {
        username: 'theme-new',
        password: 'Password123!',
      })
    ).id;
    expect(await rows().findUnique({ where: { userId: id } })).toMatchObject({
      ...NEW_ACCOUNT,
      customDark: null,
      baseColor: '#8e75ff',
    });
  });

  it('a read never gives an existing person a theme', async () => {
    await rows().deleteMany({ where: { userId } });
    expect(await get()).toMatchObject({
      ...NONE,
      baseColor: '#8e75ff',
      customBaseColor: '#8e75ff',
      customIntensity: 'minimal',
    });
  });

  it('serves an older app the theme of the current mode', async () => {
    expect(await get()).toMatchObject({
      ...BLUE_HOUR,
      ...NEW_ACCOUNT,
      customBaseColor: '#8e75ff',
      customIntensity: 'minimal',
    });
    expect(await saved({ themeMode: 'light' })).toMatchObject(FRESH_PAINT);
  });

  it('keeps the own color while themes are picked and dropped', async () => {
    await saved({ darkTheme: null, customBaseColor: '#0D9488' });
    await saved({ darkTheme: 'midnight' });
    expect(await get()).toMatchObject({
      darkTheme: 'midnight',
      baseColor: '#1d4ed8',
      customBaseColor: '#0d9488',
    });
    expect(await saved({ darkTheme: null })).toMatchObject({
      baseColor: '#0d9488',
      accentColor: 'teal',
      lightTheme: 'fresh-paint',
    });
  });

  it('stores custom looks and serves their base and nearest intensity', async () => {
    const res = await saved({
      darkTheme: null,
      customDark: { ...LOOK, base: '#AABBCC' },
      customLight: { ...LOOK, shade: 'white', tint: 1 },
    });
    expect(res).toMatchObject({
      customDark: { ...LOOK, base: '#aabbcc' },
      customLight: { ...LOOK, shade: 'white', tint: 1 },
      baseColor: '#aabbcc',
      intensity: 'vibrant',
      customBaseColor: '#8e75ff',
    });
    expect(await saved({ customDark: null })).toMatchObject({
      customDark: null,
      baseColor: '#8e75ff',
      intensity: 'minimal',
    });
    expect((await row()).customDark).toBeNull();
  });

  it('serves an unknown theme id back with the stored colors', async () => {
    expect(await saved({ darkTheme: 'from-the-future' })).toMatchObject({
      darkTheme: 'from-the-future',
      baseColor: '#8e75ff',
      intensity: 'minimal',
    });
  });

  it.each([
    [{ darkTheme: 'Not A Theme' }],
    [{ lightTheme: 'a'.repeat(33) }],
    [{ darkTheme: '' }],
    [{ customDark: { ...LOOK, shade: 'paper' } }],
    [{ customLight: { ...LOOK, shade: 'paper', extra: 1 } }],
    [{ customDark: { ...LOOK, tint: 7 } }],
    [{ customBaseColor: null }],
  ])('refuses %j and changes nothing', async (body) => {
    const before = await get();
    await patch(body).expect(400);
    expect(await get()).toEqual(before);
  });

  // What the web's useThemeSync and the native settings screen send today: the changed fields only.
  // The last is the older web's echo of all three.
  it.each([
    [{ themeMode: 'light' }],
    [{ themeMode: 'light', matchSystem: false }],
    [{ matchSystem: true }],
    [{ loadRemoteContent: false }],
    [{ baseColor: BLUE_HOUR.baseColor }],
    [{ intensity: BLUE_HOUR.intensity }],
    [
      {
        themeMode: 'light',
        accentColor: BLUE_HOUR.accentColor,
        intensity: BLUE_HOUR.intensity,
      },
    ],
  ])('an older app sending %j keeps the themes', async (body) => {
    expect(await saved(body)).toMatchObject({
      ...NEW_ACCOUNT,
      customBaseColor: '#8e75ff',
      customIntensity: 'minimal',
    });
  });

  it.each([
    [{ baseColor: '#0d9488' }, '#0d9488', 'vibrant'],
    [{ accentColor: 'rose' }, '#f43f5e', 'vibrant'],
    // An accent alone is a pick, even the name served for the theme.
    [{ accentColor: BLUE_HOUR.accentColor }, '#06b6d4', 'vibrant'],
    [{ intensity: 'balanced' }, BLUE_HOUR.baseColor, 'balanced'],
  ])(
    'an older app picking %j ends every theme and look',
    async (body, baseColor, intensity) => {
      await saved({
        customDark: LOOK,
        customLight: { ...LOOK, shade: 'paper' },
      });
      expect(await saved(body)).toMatchObject({
        ...NONE,
        baseColor,
        intensity,
        customBaseColor: baseColor,
        customIntensity: intensity,
      });
    },
  );

  // A new account's web app switches to light, then picks the Blue swatch: the light theme's name.
  it('takes the accent an older app picks after a mode switch', async () => {
    await saved({ themeMode: 'light' });
    expect(await saved({ accentColor: FRESH_PAINT.accentColor })).toMatchObject(
      {
        ...NONE,
        baseColor: '#3b82f6',
      },
    );
  });

  // An app that echoes all three fields and ignores the answer repeats the color it loaded with.
  it.each([
    ['named themes', {}],
    [
      'looks of different intensities',
      { darkTheme: null, customDark: { ...LOOK, tint: 1 } },
    ],
  ])(
    'an older app switching the mode back and forth keeps %s',
    async (_, setUp) => {
      await saved(setUp);
      const before = await get();
      const echo = {
        accentColor: before.accentColor,
        intensity: before.intensity,
      };
      for (const themeMode of ['light', 'dark', 'light', 'dark']) {
        await saved({ themeMode, ...echo });
      }
      expect(await get()).toEqual({
        ...before,
        updatedAt: expect.any(String) as string,
      });
    },
  );

  const look = JSON.stringify(LOOK).slice(1, -1);
  it.each(
    ['customDark', 'customLight'].flatMap((field) =>
      [
        '"constructor":1',
        '"constructor":0',
        '"constructor":null',
        '"__proto__":1',
        '"__proto__":{"a":1}',
        '"toString":1',
        '"prototype":1',
      ].map((key) => [field, key]),
    ),
  )('never stores the extra key of a %s with %s', async (field, key) => {
    const fields =
      field === 'customLight' ? look.replace('deep', 'paper') : look;
    // Dropped before the look is checked, or refused with it: never stored, never an error of ours.
    const answer = await request(app.getHttpServer())
      .patch('/api/appearance-settings')
      .set('Authorization', `Bearer ${token}`)
      .set('Content-Type', 'application/json')
      .send(`{"${field}":{${fields},${key}}}`);
    expect([200, 400]).toContain(answer.status);
    const stored = (await rows().findUnique({ where: { userId } }))![
      field as 'customDark' | 'customLight'
    ];
    if (stored !== null) {
      expect(Object.keys(stored).sort()).toEqual([
        'accent',
        'base',
        'shade',
        'tint',
      ]);
    }
  });

  it('a PATCH waits for one in flight and reads what it wrote', async () => {
    await rows().update({
      where: { userId },
      data: { darkTheme: null, lightTheme: null },
    });
    const other = new Client({ connectionString: process.env.DATABASE_URL });
    await other.connect();
    try {
      // The other device's write, held open under the service's lock.
      await other.query('BEGIN');
      await other.query('SELECT pg_advisory_xact_lock(hashtext($1))', [
        `appearance:${userId}`,
      ]);
      await other.query(
        `UPDATE "UserAppearanceSettings" SET "darkTheme" = 'midnight' WHERE "userId" = $1`,
        [userId],
      );
      const pending = patch({ baseColor: '#0d9488' }).then((res) => res);
      let waiting = 0;
      for (let attempt = 0; attempt < 500 && !waiting; attempt++) {
        const { rows: locks } = await other.query(
          `SELECT 1 FROM pg_locks WHERE locktype = 'advisory' AND NOT granted`,
        );
        waiting = locks.length;
      }
      expect(waiting).toBe(1);
      await other.query('COMMIT');
      expect((await pending).body).toMatchObject({
        ...NONE,
        baseColor: '#0d9488',
      });
    } finally {
      await other.end();
    }
  });

  // Both requests are held at their write, so without the lock the second has already read the
  // row as it was before the first.
  it('two PATCHes at once end as if one followed the other', async () => {
    const other = new Client({ connectionString: process.env.DATABASE_URL });
    await other.connect();
    const waiters = async (count: number) => {
      let waiting = 0;
      for (let attempt = 0; attempt < 500 && waiting < count; attempt++) {
        const { rows: locks } = await other.query(
          'SELECT 1 FROM pg_locks WHERE NOT granted',
        );
        waiting = locks.length;
      }
      expect(waiting).toBe(count);
    };
    try {
      await other.query('BEGIN');
      await other.query(
        'SELECT 1 FROM "UserAppearanceSettings" WHERE "userId" = $1 FOR UPDATE',
        [userId],
      );
      const theme = patch({ darkTheme: 'midnight' }).then((res) => res);
      await waiters(1);
      const intensity = patch({ intensity: 'balanced' }).then((res) => res);
      await waiters(2);
      await other.query('COMMIT');
      expect((await theme).body).toMatchObject({ darkTheme: 'midnight' });
      // An older app's pick keeps the color served when it writes: Midnight's.
      expect((await intensity).body).toMatchObject({
        ...NONE,
        baseColor: '#1d4ed8',
        intensity: 'balanced',
      });
    } finally {
      await other.end();
    }
  });
});

describe('Appearance settings: first-run setup (e2e)', () => {
  let app: E2eApp;

  beforeAll(async () => {
    process.env.REQUIRE_SETUP_TOKEN = 'false';
    app = await createE2eApp();
    await resetDatabase(app);
  });

  afterAll(async () => {
    delete process.env.REQUIRE_SETUP_TOKEN;
    await app.close();
  });

  it('the owner it makes starts on the new-account themes', async () => {
    const status = await request(app.getHttpServer())
      .get('/api/onboarding/status')
      .expect(200);
    await request(app.getHttpServer())
      .post('/api/onboarding/setup')
      .send({
        adminUsername: 'setup-owner',
        adminPassword: 'Password123!',
        instanceName: 'Themes',
        setupToken: (status.body as { setupToken: string }).setupToken,
      })
      .expect(200);
    const { accessToken } = await loginUser(app, 'setup-owner', 'Password123!');
    expect(await api(app, accessToken).get()).toMatchObject(NEW_ACCOUNT);
  });
});

/**
 * The migration applied to a database with a row from before it. Runs in a
 * database of its own, next to the suite's.
 */
describe('Appearance settings: theme migration (e2e)', () => {
  const MIGRATIONS = join(__dirname, '../prisma/migrations');
  const MIGRATION = '20261225120000_add_theme_settings';
  const suiteUrl = process.env.DATABASE_URL!;
  const url = new URL(suiteUrl);
  const name = `${url.pathname.slice(1)}_theme_migration`;
  url.pathname = `/${name}`;
  let app: E2eApp | undefined;

  const query = async (connectionString: string, ...statements: string[]) => {
    const client = new Client({ connectionString });
    await client.connect();
    try {
      let result: unknown[] = [];
      for (const sql of statements) result = (await client.query(sql)).rows;
      return result;
    } finally {
      await client.end();
    }
  };
  const sqlOf = (migration: string) =>
    readFileSync(join(MIGRATIONS, migration, 'migration.sql'), 'utf8');

  beforeAll(async () => {
    await query(
      suiteUrl,
      `DROP DATABASE IF EXISTS "${name}" WITH (FORCE)`,
      `CREATE DATABASE "${name}"`,
    );
  });

  afterAll(async () => {
    process.env.DATABASE_URL = suiteUrl;
    await app?.close();
    await query(suiteUrl, `DROP DATABASE IF EXISTS "${name}" WITH (FORCE)`);
  });

  it('leaves an existing row and its look as they were', async () => {
    const all = readdirSync(MIGRATIONS)
      .filter((entry) => /^\d/.test(entry))
      .sort();
    expect(all).toContain(MIGRATION);
    const connectionString = url.toString();
    await query(
      connectionString,
      ...all.filter((entry) => entry < MIGRATION).map(sqlOf),
    );
    await query(
      connectionString,
      `INSERT INTO "User" ("id", "username", "hashedPassword")
       VALUES ('old', 'old-themes', '${await bcrypt.hash('Password123!', 10)}')`,
      `INSERT INTO "UserAppearanceSettings"
         ("id", "userId", "themeMode", "baseColor", "accentColor", "intensity", "updatedAt")
       VALUES ('old-row', 'old', 'light', '#123456', 'slate', 'balanced', now())`,
    );
    const read = () =>
      query(connectionString, `SELECT * FROM "UserAppearanceSettings"`);
    const [before] = (await read()) as Body[];

    await query(
      connectionString,
      ...all.filter((entry) => entry >= MIGRATION).map(sqlOf),
    );

    // Columns added by later migrations arrive with their defaults
    expect(await read()).toEqual([
      { ...before, ...NONE, keepVoiceOutOfReplays: false },
    ]);
    process.env.DATABASE_URL = connectionString;
    app = await createE2eApp();
    const { accessToken } = await loginUser(app, 'old-themes', 'Password123!');
    const old = api(app, accessToken);
    const look = {
      themeMode: 'light',
      baseColor: '#123456',
      accentColor: 'slate',
      intensity: 'balanced',
    };
    expect(await old.get()).toMatchObject({ ...look, ...NONE });
    // As before: an echoed accent does not reset the custom color.
    const res = await old
      .patch({ themeMode: 'dark', accentColor: 'slate' })
      .expect(200);
    expect(res.body).toMatchObject({ ...look, themeMode: 'dark', ...NONE });
  });
});
