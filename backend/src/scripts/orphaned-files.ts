/**
 * Lists stored files that no database row points at (local storage and S3).
 * It only reports unless `--delete` is given.
 *
 *   node dist/src/scripts/orphaned-files.js [--delete] [--min-age-days=7]
 *
 * See docs-site/docs/operations/orphaned-files.md.
 */
import { Dirent, promises as fs } from 'fs';
import * as path from 'path';
import {
  DeleteObjectCommand,
  ListObjectsV2Command,
  S3Client,
} from '@aws-sdk/client-s3';
import { PrismaClient, StorageType } from '@prisma/client';
import { PrismaPg } from '@prisma/adapter-pg';

export interface StoredObject {
  storage: StorageType;
  /** Absolute path (LOCAL) or object key (S3). */
  key: string;
  size: number;
  modifiedAt: Date;
}

export interface FileRow {
  storageType: StorageType;
  storagePath: string;
  thumbnailPath: string | null;
}

export interface Options {
  delete: boolean;
  minAgeDays: number;
}

export const DEFAULT_MIN_AGE_DAYS = 7;

export function parseOptions(args: string[]): Options {
  const options = { delete: false, minAgeDays: DEFAULT_MIN_AGE_DAYS };
  for (const arg of args) {
    const age = /^--min-age-days=(\d+)$/.exec(arg);
    if (arg === '--delete') options.delete = true;
    else if (age) options.minAgeDays = Number(age[1]);
    else throw new Error(`Unknown argument: ${arg}`);
  }
  // A file is stored a moment before its row is written
  if (options.minAgeDays < 1) {
    throw new Error('--min-age-days must be at least 1');
  }
  return options;
}

/** Regular files under `root`, without following links or entering `skip`. */
export async function listLocalFiles(
  root: string,
  skip: string[] = [],
): Promise<StoredObject[]> {
  const found: StoredObject[] = [];
  const skipped = new Set(skip.map((dir) => path.resolve(dir)));
  const walk = async (dir: string): Promise<void> => {
    if (skipped.has(dir)) return;
    let entries: Dirent[];
    try {
      entries = await fs.readdir(dir, { withFileTypes: true });
    } catch (error) {
      if ((error as NodeJS.ErrnoException).code === 'ENOENT') return;
      throw error;
    }
    for (const entry of entries) {
      const full = path.join(dir, entry.name);
      if (entry.isDirectory()) await walk(full);
      else if (entry.isFile()) {
        const stats = await fs.stat(full);
        found.push({
          storage: StorageType.LOCAL,
          key: full,
          size: stats.size,
          modifiedAt: stats.mtime,
        });
      }
    }
  };
  await walk(path.resolve(root));
  return found;
}

export async function listS3Objects(
  client: S3Client,
  bucket: string,
): Promise<StoredObject[]> {
  const found: StoredObject[] = [];
  let token: string | undefined;
  do {
    const page = await client.send(
      new ListObjectsV2Command({ Bucket: bucket, ContinuationToken: token }),
    );
    for (const object of page.Contents ?? []) {
      found.push({
        storage: StorageType.S3,
        key: object.Key!,
        size: object.Size ?? 0,
        modifiedAt: object.LastModified ?? new Date(),
      });
    }
    token = page.IsTruncated ? page.NextContinuationToken : undefined;
  } while (token);
  return found;
}

/** Only names this application gives a file are ever deleted. */
export function isApplicationFile(key: string): boolean {
  const name = path.basename(key);
  const parent = path.basename(path.dirname(key));
  return (
    // An upload (multer's name)
    /^[0-9a-f]{32}$/.test(name) ||
    (parent === 'thumbnails' && /^[0-9a-f-]{36}\.jpg(\.tmp)?$/.test(name)) ||
    /^replay-\d+[\w-]*\.mp4$/.test(name)
  );
}

export function findOrphans(objects: StoredObject[], rows: FileRow[]) {
  const referenced = new Set<string>();
  const rowStorages = new Set<StorageType>();
  for (const row of rows) {
    rowStorages.add(row.storageType);
    for (const stored of [row.storagePath, row.thumbnailPath]) {
      if (!stored) continue;
      const key =
        row.storageType === StorageType.LOCAL ? path.resolve(stored) : stored;
      referenced.add(`${row.storageType}:${key}`);
    }
  }
  const matched = new Set<StorageType>();
  const orphans: StoredObject[] = [];
  for (const object of objects) {
    if (referenced.has(`${object.storage}:${object.key}`)) {
      matched.add(object.storage);
    } else {
      orphans.push(object);
    }
  }
  // Rows exist but not one of their files was listed: the script is most
  // likely looking in the wrong directory or bucket
  const unmatched = [...rowStorages].filter((type) => !matched.has(type));
  return { orphans, unmatched };
}

export async function run(
  options: Options,
  objects: StoredObject[],
  rows: FileRow[],
  remove: (object: StoredObject) => Promise<void>,
  log: (line: string) => void,
  now = new Date(),
): Promise<{ orphans: StoredObject[]; deleted: StoredObject[] }> {
  const { orphans, unmatched } = findOrphans(objects, rows);
  let bytes = 0;
  for (const orphan of orphans) {
    bytes += orphan.size;
    log(
      `${orphan.storage}\t${orphan.size}\t${orphan.modifiedAt.toISOString()}\t${orphan.key}`,
    );
  }
  log(`${orphans.length} stored files with no database row, ${bytes} bytes.`);

  const deleted: StoredObject[] = [];
  if (!options.delete) {
    log('Nothing was deleted. Run with --delete to remove them.');
    return { orphans, deleted };
  }

  const cutoff = now.getTime() - options.minAgeDays * 24 * 60 * 60 * 1000;
  for (const orphan of orphans) {
    if (
      unmatched.includes(orphan.storage) ||
      orphan.modifiedAt.getTime() > cutoff ||
      !isApplicationFile(orphan.key)
    ) {
      continue;
    }
    await remove(orphan);
    deleted.push(orphan);
  }
  for (const storage of unmatched) {
    log(
      `Nothing deleted from ${storage}: the database has ${storage} files, but none of them is in the listing. Check the storage settings.`,
    );
  }
  log(
    `Deleted ${deleted.length} of them (older than ${options.minAgeDays} days, with a name the application gives).`,
  );
  return { orphans, deleted };
}

async function main(): Promise<void> {
  const options = parseOptions(process.argv.slice(2));
  const env = process.env;

  const uploads = env.FILE_UPLOAD_DEST || './uploads';
  const clips = env.REPLAY_CLIPS_PATH || '/app/uploads/replays';
  const segments = env.REPLAY_SEGMENTS_PATH ? [env.REPLAY_SEGMENTS_PATH] : [];
  const local = new Map<string, StoredObject>();
  for (const root of [uploads, clips]) {
    for (const object of await listLocalFiles(root, segments)) {
      local.set(object.key, object);
    }
  }

  const bucket = env.S3_BUCKET;
  const s3 = bucket
    ? new S3Client({
        region: env.S3_REGION || 'us-east-1',
        ...(env.S3_ENDPOINT
          ? {
              endpoint: env.S3_ENDPOINT,
              forcePathStyle: ['true', '1', 'yes'].includes(
                (env.S3_FORCE_PATH_STYLE ?? '').trim().toLowerCase(),
              ),
            }
          : {}),
        ...(env.S3_ACCESS_KEY_ID && env.S3_SECRET_ACCESS_KEY
          ? {
              credentials: {
                accessKeyId: env.S3_ACCESS_KEY_ID,
                secretAccessKey: env.S3_SECRET_ACCESS_KEY,
              },
            }
          : {}),
      })
    : null;
  const objects = [
    ...local.values(),
    ...(s3 ? await listS3Objects(s3, bucket!) : []),
  ];

  // Read the rows after listing, so a file stored meanwhile has its row
  const db = new PrismaClient({
    adapter: new PrismaPg({ connectionString: env.DATABASE_URL }),
  });
  try {
    const rows = await db.file.findMany({
      select: { storageType: true, storagePath: true, thumbnailPath: true },
    });
    await run(
      options,
      objects,
      rows,
      async (object) => {
        if (object.storage === StorageType.LOCAL) {
          await fs.unlink(object.key);
        } else {
          await s3!.send(
            new DeleteObjectCommand({ Bucket: bucket, Key: object.key }),
          );
        }
      },
      (line) => console.log(line),
    );
  } finally {
    await db.$disconnect();
  }
}

if (require.main === module) {
  main().catch((error) => {
    console.error(error);
    process.exit(1);
  });
}
