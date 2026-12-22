import { promises as fs } from 'fs';
import * as os from 'os';
import * as path from 'path';
import {
  FileRow,
  listLocalFiles,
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

  const rows = (): FileRow[] => [
    {
      storageType: 'LOCAL',
      storagePath: path.join(dir, UPLOAD),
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
    const { deleted, left } = await go(['--delete']);
    expect(names(deleted)).toEqual([ORPHAN]);
    expect(left).toEqual([UPLOAD, RECENT, 'notes.txt']);
  });

  it('deletes nothing when no file of any row is found', async () => {
    const { remove } = await go(
      ['--delete'],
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
    );
    expect(names(orphans)).toEqual([ORPHAN]);
  });

  it('refuses a zero age limit and unknown arguments', () => {
    expect(() => parseOptions(['--min-age-days=0'])).toThrow();
    expect(() => parseOptions(['--force'])).toThrow();
  });
});
