import { readdirSync, readFileSync } from 'fs';
import { join } from 'path';
import * as bcrypt from 'bcrypt';
import { Client } from 'pg';
import * as request from 'supertest';
import { createE2eApp, E2eApp } from './helpers/e2e-app';

const MIGRATIONS = join(__dirname, '../prisma/migrations');
const MIGRATION = '20261224120000_add_oidc_accounts';

/**
 * The migration for accounts without a password (#287), applied to a database
 * with accounts from before it: all of them still sign in. Runs in a database
 * of its own, next to the suite's.
 */
describe('OIDC accounts migration (e2e)', () => {
  const suiteUrl = process.env.DATABASE_URL!;
  const url = new URL(suiteUrl);
  const name = `${url.pathname.slice(1)}_oidc_migration`;
  url.pathname = `/${name}`;
  let app: E2eApp | undefined;

  const query = async (connectionString: string, ...statements: string[]) => {
    const client = new Client({ connectionString });
    await client.connect();
    try {
      let rows: unknown[] = [];
      for (const sql of statements) rows = (await client.query(sql)).rows;
      return rows;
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

  it('keeps every existing account able to sign in', async () => {
    const all = readdirSync(MIGRATIONS)
      .filter((entry) => /^\d/.test(entry))
      .sort();
    expect(all).toContain(MIGRATION);
    const connectionString = url.toString();
    await query(
      connectionString,
      ...all.filter((entry) => entry < MIGRATION).map(sqlOf),
    );

    const accounts = [
      { username: 'old-owner', password: 'Owner-password-1', role: 'OWNER' },
      { username: 'old-user', password: 'User-password-1', role: 'USER' },
    ];
    for (const { username, password, role } of accounts) {
      await query(
        connectionString,
        `INSERT INTO "User" ("id", "username", "hashedPassword", "role")
         VALUES ('${username}', '${username}', '${await bcrypt.hash(password, 10)}', '${role}')`,
      );
    }
    await query(
      connectionString,
      `INSERT INTO "InstanceSettings" ("id", "name", "updatedAt")
       VALUES ('old-settings', 'Old', now())`,
    );

    await query(connectionString, sqlOf(MIGRATION));

    await expect(
      query(
        connectionString,
        'SELECT "passwordSignIn" FROM "InstanceSettings"',
      ),
    ).resolves.toEqual([{ passwordSignIn: true }]);
    // Today's app needs today's schema
    const later = all.filter((entry) => entry > MIGRATION);
    if (later.length) await query(connectionString, ...later.map(sqlOf));
    process.env.DATABASE_URL = connectionString;
    app = await createE2eApp();
    for (const { username, password } of accounts) {
      await request(app.getHttpServer())
        .post('/api/auth/login')
        .send({ username, password })
        .expect(200);
    }
  });
});
