import { promises as fs } from 'fs';
import * as os from 'os';
import * as path from 'path';
import {
  FileRow,
  isApplicationFile,
  listLocalFiles,
  listLocalRoots,
  localStorageRoots,
  parseOptions,
  run,
  StoredObject,
} from './orphaned-files';

const DAY = 24 * 60 * 60 * 1000;
const UPLOAD = 'a'.repeat(32);
const ORPHAN = 'b'.repeat(32);
const RECENT = 'c'.repeat(32);

describe('orphaned files script', () => {
  let dir: string;

  beforeEach(async () => {
    dir = await fs.mkdtemp(path.join(os.tmpdir(), 'orphans-'));
    for (const name of [UPLOAD, ORPHAN, RECENT, 'notes.txt']) {
      await fs.writeFile(path.join(dir, name), 'x');
      if (name !== RECENT) {
        const old = new Date(Date.now() - 30 * DAY);
        await fs.utimes(path.join(dir, name), old, old);
      }
    }
  });

  afterEach(async () => {
    await fs.rm(dir, { recursive: true, force: true });
  });

  const rows = (root = dir): FileRow[] => [
    {
      storageType: 'LOCAL',
      storagePath: path.join(root, UPLOAD),
      thumbnailPath: null,
    },
  ];
  const names = (objects: StoredObject[]) =>
    objects.map((o) => path.basename(o.key)).sort();

  async function go(args: string[], dbRows = rows()) {
    const remove = jest.fn((object: StoredObject) => fs.unlink(object.key));
    const result = await run(
      parseOptions(args),
      await listLocalFiles(dir),
      dbRows,
      remove,
      () => {},
      () => Promise.resolve(dbRows),
    );
    return { ...result, remove, left: (await fs.readdir(dir)).sort() };
  }

  it('only reports by default', async () => {
    const { orphans, remove, left } = await go([]);
    expect(names(orphans)).toEqual([ORPHAN, RECENT, 'notes.txt']);
    expect(remove).not.toHaveBeenCalled();
    expect(left).toHaveLength(4);
  });

  it('deletes only old files with a name the application gives', async () => {
    const { deleted, left } = await go(['--delete', '--allow-mostly-orphans']);
    expect(names(deleted)).toEqual([ORPHAN]);
    expect(left).toEqual([UPLOAD, RECENT, 'notes.txt']);
  });

  it('refuses when more than half of the files have no row', async () => {
    const { remove, refused } = await go(['--delete']);
    expect(remove).not.toHaveBeenCalled();
    expect(refused).toEqual(['LOCAL']);
  });

  it('deletes nothing from a storage type with no row at all', async () => {
    const { remove, refused } = await go(
      ['--delete', '--allow-mostly-orphans'],
      [],
    );
    expect(remove).not.toHaveBeenCalled();
    expect(refused).toEqual(['LOCAL']);
  });

  it('deletes nothing when no file of any row is found', async () => {
    const { remove } = await go(
      ['--delete', '--allow-mostly-orphans'],
      [
        {
          storageType: 'LOCAL',
          storagePath: '/elsewhere/file',
          thumbnailPath: null,
        },
      ],
    );
    expect(remove).not.toHaveBeenCalled();
  });

  it('keeps thumbnails and S3 objects that have a row', async () => {
    const modifiedAt = new Date(0);
    const objects: StoredObject[] = [
      { storage: 'S3', key: 'k', size: 1, modifiedAt },
      { storage: 'S3', key: 'thumbnails/t.jpg', size: 1, modifiedAt },
      { storage: 'S3', key: ORPHAN, size: 1, modifiedAt },
    ];
    const { orphans } = await run(
      parseOptions([]),
      objects,
      [
        {
          storageType: 'S3',
          storagePath: 'k',
          thumbnailPath: 'thumbnails/t.jpg',
        },
      ],
      jest.fn(),
      () => {},
      () => Promise.resolve([]),
    );
    expect(names(orphans)).toEqual([ORPHAN]);
  });

  it.each([
    [ORPHAN, true],
    [`thumbnails/${'1'.repeat(36)}.jpg`, true],
    [`backup/${ORPHAN}`, false],
    [`other/thumbnails/${'1'.repeat(36)}.jpg`, false],
    ['replay-1700000000000.mp4', false],
  ])('treats the S3 key %s as ours: %s', (key, ours) => {
    const object = { storage: 'S3', key, size: 1, modifiedAt: new Date(0) };
    expect(isApplicationFile(object as StoredObject)).toBe(ours);
  });

  it('matches local files by their place under the root', async () => {
    const clip = `${'2'.repeat(36)}/replay-1700000000000.mp4`;
    for (const name of [`backup/${ORPHAN}`, clip]) {
      await fs.mkdir(path.dirname(path.join(dir, name)), { recursive: true });
      await fs.writeFile(path.join(dir, name), 'x');
    }
    const found = await listLocalFiles(dir);
    const ours = found.filter(isApplicationFile).map((o) => o.relativePath);
    expect(ours).toContain(clip);
    expect(ours).not.toContain(`backup/${ORPHAN}`);
  });

  it('matches a row that names the file through a link', async () => {
    const link = `${dir}-link`;
    await fs.symlink(dir, link);
    try {
      const { orphans } = await go([], rows(link));
      expect(names(orphans)).not.toContain(UPLOAD);
    } finally {
      await fs.unlink(link);
    }
  });

  it('keeps a file whose row appeared after the comparison', async () => {
    const remove = jest.fn();
    const { deleted } = await run(
      parseOptions(['--delete', '--allow-mostly-orphans']),
      await listLocalFiles(dir),
      rows(),
      remove,
      () => {},
      (object) =>
        Promise.resolve([
          {
            storageType: 'LOCAL',
            storagePath: object.key,
            thumbnailPath: null,
          },
        ]),
    );
    expect(deleted).toEqual([]);
    expect(remove).not.toHaveBeenCalled();
  });

  describe('local folders', () => {
    const CLIP = `${'2'.repeat(36)}/replay-1700000000000.mp4`;

    it('includes the new and old default clips folders when REPLAY_CLIPS_PATH is unset', () => {
      expect(
        localStorageRoots({ FILE_UPLOAD_DEST: '/custom/uploads' }),
      ).toEqual([
        '/custom/uploads',
        '/custom/uploads/replays',
        '/app/uploads/replays',
      ]);
      expect(localStorageRoots({})).toEqual([
        path.resolve('./uploads'),
        path.resolve('./uploads/replays'),
        '/app/uploads/replays',
      ]);
    });

    it('lists only the configured clips folder when REPLAY_CLIPS_PATH is set', () => {
      expect(
        localStorageRoots({
          FILE_UPLOAD_DEST: '/custom/uploads',
          REPLAY_CLIPS_PATH: '/custom/clips',
        }),
      ).toEqual(['/custom/uploads', '/custom/clips']);
    });

    it('lists a file in the new and old clips folders once each', async () => {
      const uploads = await fs.mkdtemp(path.join(os.tmpdir(), 'uploads-'));
      const oldClips = await fs.mkdtemp(path.join(os.tmpdir(), 'old-clips-'));
      try {
        const newClips = path.join(uploads, 'replays');
        for (const root of [newClips, oldClips]) {
          const file = path.join(root, CLIP);
          await fs.mkdir(path.dirname(file), { recursive: true });
          await fs.writeFile(file, 'x');
        }
        const roots = [uploads, newClips, oldClips, oldClips];
        const found = await listLocalRoots(roots);
        expect(found.map((o) => o.key).sort()).toEqual(
          [path.join(newClips, CLIP), path.join(oldClips, CLIP)].sort(),
        );
        // Both are still recognized as clips despite the nested uploads root
        expect(found.filter(isApplicationFile)).toHaveLength(2);
      } finally {
        await fs.rm(uploads, { recursive: true, force: true });
        await fs.rm(oldClips, { recursive: true, force: true });
      }
    });

    it('lists a file once when one folder is inside the other', async () => {
      const outer = await fs.mkdtemp(path.join(os.tmpdir(), 'outer-'));
      try {
        const inner = path.join(outer, 'replays');
        const file = path.join(inner, CLIP);
        await fs.mkdir(path.dirname(file), { recursive: true });
        await fs.writeFile(file, 'x');
        for (const roots of [
          [outer, inner],
          [inner, outer],
        ]) {
          const found = await listLocalRoots(roots);
          expect(found.map((o) => o.key)).toEqual([file]);
          expect(isApplicationFile(found[0])).toBe(true);
        }
      } finally {
        await fs.rm(outer, { recursive: true, force: true });
      }
    });

    it('lists a file once when both folders are the same', async () => {
      const clips = await fs.mkdtemp(path.join(os.tmpdir(), 'clips-'));
      try {
        const file = path.join(clips, CLIP);
        await fs.mkdir(path.dirname(file), { recursive: true });
        await fs.writeFile(file, 'x');
        const found = await listLocalRoots([clips, clips]);
        expect(found.map((o) => o.key)).toEqual([file]);
        expect(isApplicationFile(found[0])).toBe(true);
      } finally {
        await fs.rm(clips, { recursive: true, force: true });
      }
    });

    it('does not fail on a clips folder that does not exist', async () => {
      const uploads = await fs.mkdtemp(path.join(os.tmpdir(), 'uploads-'));
      try {
        const missing = path.join(uploads, 'missing');
        const uploadFile = path.join(uploads, ORPHAN);
        await fs.writeFile(uploadFile, 'x');
        const found = await listLocalRoots([uploads, missing]);
        expect(found.map((o) => o.key)).toEqual([uploadFile]);
      } finally {
        await fs.rm(uploads, { recursive: true, force: true });
      }
    });
  });

  it('refuses a zero age limit and unknown arguments', () => {
    expect(() => parseOptions(['--min-age-days=0'])).toThrow();
    expect(() => parseOptions(['--force'])).toThrow();
  });
});
