/**
 * Lists stored files that no database row points at (local storage and S3),
 * and avatars and banners that nothing uses any more. It only reports unless
 * `--delete` is given.
 *
 *   node dist/src/scripts/orphaned-files.js [--delete] [--min-age-days=7]
 *     [--allow-mostly-orphans]
 *
 * See docs-site/docs/operations/orphaned-files.md.
 */
import { Dirent, promises as fs, realpathSync } from 'fs';
import * as path from 'path';
import {
  DeleteObjectCommand,
  ListObjectsV2Command,
  S3Client,
} from '@aws-sdk/client-s3';
import { Prisma, PrismaClient, StorageType } from '@prisma/client';
import { PrismaPg } from '@prisma/adapter-pg';
import {
  BULK_DELETE_TRANSACTION,
  releaseUnusedProfilePictures,
  UNUSED_PROFILE_PICTURE,
} from '@/common/utils/file-release.utils';
import {
  LEGACY_REPLAY_CLIPS_PATH,
  replayClipsPath,
} from '@/common/utils/replay-clips-path.util';

export interface StoredObject {
  storage: StorageType;
  /** Absolute path (LOCAL) or object key (S3). */
  key: string;
  size: number;
  modifiedAt: Date;
  /** LOCAL only: the path relative to the directory it was listed from. */
  relativePath?: string;
}

export interface FileRow {
  storageType: StorageType;
  storagePath: string;
  thumbnailPath: string | null;
}

export interface Options {
  delete: boolean;
  minAgeDays: number;
  /** Delete even where most of the listing has no database row. */
  allowMostlyOrphans: boolean;
}

export const DEFAULT_MIN_AGE_DAYS = 7;

export function parseOptions(args: string[]): Options {
  const options = {
    delete: false,
    minAgeDays: DEFAULT_MIN_AGE_DAYS,
    allowMostlyOrphans: false,
  };
  for (const arg of args) {
    const age = /^--min-age-days=(\d+)$/.exec(arg);
    if (arg === '--delete') options.delete = true;
    else if (arg === '--allow-mostly-orphans')
      options.allowMostlyOrphans = true;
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
          relativePath: path.relative(path.resolve(root), full),
        });
      }
    }
  };
  await walk(path.resolve(root));
  return found;
}

/**
 * Directories the script lists local files from: uploads, saved clips and,
 * when REPLAY_CLIPS_PATH is not set, the folder older versions saved clips in.
 */
export function localStorageRoots(
  env: Record<string, string | undefined>,
): string[] {
  const uploads = env.FILE_UPLOAD_DEST || './uploads';
  const roots = [path.resolve(uploads), replayClipsPath(env)];
  if (!env.REPLAY_CLIPS_PATH) roots.push(LEGACY_REPLAY_CLIPS_PATH);
  return [...new Set(roots)];
}

/**
 * Regular files under each of `roots`, each file listed once. A file under
 * more than one root (the same folder twice, or one folder inside the other)
 * takes its relativePath from the deepest root, so it is still recognized.
 */
export async function listLocalRoots(
  roots: string[],
  skip: string[] = [],
): Promise<StoredObject[]> {
  // Deepest first: a file under a nested root keeps that root's relativePath
  const deepestFirst = [
    ...new Set(roots.map((root) => path.resolve(root))),
  ].sort((a, b) => b.length - a.length);
  const byKey = new Map<string, StoredObject>();
  for (const root of deepestFirst) {
    for (const object of await listLocalFiles(root, skip)) {
      if (!byKey.has(object.key)) byKey.set(object.key, object);
    }
  }
  return [...byKey.values()];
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

const UUID = '[0-9a-f-]{36}';
/** An upload (multer's name) or a video or image thumbnail, as S3 keys. */
const APPLICATION_KEY = new RegExp(`^([0-9a-f]{32}|thumbnails/${UUID}\\.jpg)$`);
/** The same relative to a local root, plus scratch thumbnails and clips. */
const APPLICATION_PATH = new RegExp(
  `^([0-9a-f]{32}|thumbnails/${UUID}\\.jpg(\\.tmp)?|(${UUID}/)?replay-\\d+[\\w-]*\\.mp4)$`,
);

/**
 * Only files where and as this application stores them are ever deleted: the
 * whole S3 key, or the whole path under a local directory, has to fit.
 */
export function isApplicationFile(object: StoredObject): boolean {
  if (object.storage === StorageType.S3) {
    return APPLICATION_KEY.test(object.key);
  }
  return APPLICATION_PATH.test(object.relativePath ?? '');
}

/** A local path with its links followed, so two names of one file match. */
function canonical(file: string): string {
  try {
    return realpathSync(file);
  } catch {
    return path.resolve(file);
  }
}

export function findOrphans(objects: StoredObject[], rows: FileRow[]) {
  const referenced = new Set<string>();
  for (const row of rows) {
    for (const stored of [row.storagePath, row.thumbnailPath]) {
      if (!stored) continue;
      const key =
        row.storageType === StorageType.LOCAL ? canonical(stored) : stored;
      referenced.add(`${row.storageType}:${key}`);
    }
  }
  return objects.filter((object) => {
    const key =
      object.storage === StorageType.LOCAL ? canonical(object.key) : object.key;
    return !referenced.has(`${object.storage}:${key}`);
  });
}

/**
 * Why nothing may be deleted from a storage type, for each that has orphans
 * and looks wrong: most likely the script and the database don't belong
 * together.
 */
function findRefusals(
  objects: StoredObject[],
  orphans: StoredObject[],
  allowMostlyOrphans: boolean,
): Map<StorageType, string> {
  const refusals = new Map<StorageType, string>();
  for (const storage of new Set(orphans.map((o) => o.storage))) {
    const listed = objects.filter((o) => o.storage === storage).length;
    const orphaned = orphans.filter((o) => o.storage === storage).length;
    if (orphaned === listed) {
      refusals.set(
        storage,
        `none of the ${listed} listed files has a database row. Check the database and storage settings.`,
      );
    } else if (orphaned * 2 > listed && !allowMostlyOrphans) {
      refusals.set(
        storage,
        `${orphaned} of ${listed} listed files have no database row, more than half. Check the list, then add --allow-mostly-orphans.`,
      );
    }
  }
  return refusals;
}

export async function run(
  options: Options,
  objects: StoredObject[],
  rows: FileRow[],
  remove: (object: StoredObject) => Promise<void>,
  log: (line: string) => void,
  /** The rows that may point at one object, read from the database now. */
  rowsFor: (object: StoredObject) => Promise<FileRow[]>,
  now = new Date(),
): Promise<{
  orphans: StoredObject[];
  deleted: StoredObject[];
  refused: StorageType[];
}> {
  const orphans = findOrphans(objects, rows);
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
    return { orphans, deleted, refused: [] };
  }

  const refusals = findRefusals(objects, orphans, options.allowMostlyOrphans);
  const cutoff = now.getTime() - options.minAgeDays * 24 * 60 * 60 * 1000;
  for (const orphan of orphans) {
    if (
      refusals.has(orphan.storage) ||
      orphan.modifiedAt.getTime() > cutoff ||
      !isApplicationFile(orphan) ||
      // A row may have appeared since the listing was compared
      findOrphans([orphan], await rowsFor(orphan)).length === 0
    ) {
      continue;
    }
    await remove(orphan);
    deleted.push(orphan);
  }
  for (const [storage, reason] of refusals) {
    log(`Refusing to delete from ${storage}: ${reason}`);
  }
  log(
    `Deleted ${deleted.length} of them (older than ${options.minAgeDays} days, with a name the application gives).`,
  );
  return { orphans, deleted, refused: [...refusals.keys()] };
}

/**
 * Avatars and banners replaced before replacing one deleted its file. These
 * have a row, so they are not orphans: with --delete they are marked deleted,
 * and the backend's clean-up job removes their files.
 */
export async function releaseOldProfilePictures(
  db: Pick<PrismaClient, '$queryRaw' | '$transaction'>,
  options: Options,
  log: (line: string) => void,
): Promise<void> {
  const unused = await db.$queryRaw<
    { id: string; size: number; uploadedAt: Date }[]
  >`
    SELECT f."id", f."size", f."uploadedAt" FROM "File" f
    WHERE ${UNUSED_PROFILE_PICTURE} ORDER BY f."id"`;
  for (const file of unused) {
    log(`picture\t${file.size}\t${file.uploadedAt.toISOString()}\t${file.id}`);
  }
  log(`${unused.length} avatars and banners that nothing uses.`);
  if (!options.delete || unused.length === 0) return;

  // A new upload is not in use until the profile is saved
  const picked = Prisma.sql`
    f."id" IN (${Prisma.join(unused.map((file) => file.id))})
    AND f."uploadedAt" < (now() AT TIME ZONE 'utc')
      - make_interval(days => ${options.minAgeDays}::int)`;
  await db.$transaction(
    (tx) => releaseUnusedProfilePictures(tx, picked),
    // Takes all those users' rows, and may wait for them
    BULK_DELETE_TRANSACTION,
  );
  log(
    `Marked those uploaded more than ${options.minAgeDays} days ago as deleted.`,
  );
}

async function main(): Promise<void> {
  const options = parseOptions(process.argv.slice(2));
  const env = process.env;

  const segments = env.REPLAY_SEGMENTS_PATH ? [env.REPLAY_SEGMENTS_PATH] : [];
  const local = await listLocalRoots(localStorageRoots(env), segments);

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
  const objects = [...local, ...(s3 ? await listS3Objects(s3, bucket!) : [])];

  // Read the rows after listing, so a file stored meanwhile has its row
  const db = new PrismaClient({
    adapter: new PrismaPg({ connectionString: env.DATABASE_URL }),
  });
  try {
    const select = {
      storageType: true,
      storagePath: true,
      thumbnailPath: true,
    } as const;
    const rows = await db.file.findMany({ select });
    const { refused } = await run(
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
      (object) => {
        // Local rows may name the file through another path: match the name
        const match =
          object.storage === StorageType.LOCAL
            ? { endsWith: path.basename(object.key) }
            : object.key;
        return db.file.findMany({
          where: {
            storageType: object.storage,
            OR: [{ storagePath: match }, { thumbnailPath: match }],
          },
          select,
        });
      },
    );
    if (refused.length > 0) process.exitCode = 1;
    await releaseOldProfilePictures(db, options, (line) => console.log(line));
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
