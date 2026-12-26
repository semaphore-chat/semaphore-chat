import { readdirSync, readFileSync } from 'fs';
import { join } from 'path';
import { Client } from 'pg';

const MIGRATIONS = join(__dirname, '../prisma/migrations');
const MIGRATION = '20261225000000_default_max_file_size_1gb';

/**
 * The migration that raises the default largest upload to 1 GB, on databases
 * with settings from before it. Each runs in a database of its own.
 */
describe('Max file size default migration (e2e)', () => {
  const suiteUrl = process.env.DATABASE_URL!;
  const url = new URL(suiteUrl);
  const name = `${url.pathname.slice(1)}_max_file_migration`;
  url.pathname = `/${name}`;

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
  const drop = () =>
    query(suiteUrl, `DROP DATABASE IF EXISTS "${name}" WITH (FORCE)`);

  afterAll(drop);

  it.each([
    ['the old default', 524288000, '1073741824'],
    ["an admin's smaller choice", 104857600, '104857600'],
    ["an admin's 1 GB", 1073741824, '1073741824'],
  ])('leaves %s as %s -> %s', async (_, before, after) => {
    await drop();
    await query(suiteUrl, `CREATE DATABASE "${name}"`);
    const connectionString = url.toString();
    await query(
      connectionString,
      ...readdirSync(MIGRATIONS)
        .filter((entry) => /^\d/.test(entry) && entry < MIGRATION)
        .sort()
        .map(sqlOf),
      `INSERT INTO "InstanceSettings" ("id", "name", "updatedAt", "maxFileSizeBytes")
       VALUES ('old', 'Old', now(), ${before})`,
    );

    await query(
      connectionString,
      sqlOf(MIGRATION),
      `INSERT INTO "InstanceSettings" ("id", "name", "updatedAt")
       VALUES ('new', 'New', now())`,
    );

    expect(
      await query(
        connectionString,
        `SELECT "id", "maxFileSizeBytes"::text AS "max"
         FROM "InstanceSettings" ORDER BY "id" DESC`,
      ),
    ).toEqual([
      { id: 'old', max: after },
      { id: 'new', max: '1073741824' },
    ]);
  });
});
