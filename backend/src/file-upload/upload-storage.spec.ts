import * as fs from 'fs';
import * as os from 'os';
import * as path from 'path';
import { PassThrough, Writable } from 'stream';
import type { Request } from 'express';
import { uploadStorage } from './upload-storage';

describe('uploadStorage', () => {
  let dir: string;

  beforeEach(() => {
    dir = fs.mkdtempSync(path.join(os.tmpdir(), 'upload-storage-'));
  });

  afterEach(() => {
    jest.restoreAllMocks();
    fs.rmSync(dir, { recursive: true, force: true });
  });

  const store = () => {
    const stream = new PassThrough();
    stream.end('content');
    const file = { stream } as unknown as Express.Multer.File;
    return new Promise<Error | null>((resolve) => {
      uploadStorage(dir)._handleFile({} as Request, file, (error) =>
        resolve((error as Error) ?? null),
      );
    });
  };

  it('keeps a file written in full', async () => {
    await expect(store()).resolves.toBeNull();
    expect(fs.readdirSync(dir)).toHaveLength(1);
  });

  it('removes the partial file and reports the error when writing fails', async () => {
    const failure = new Error('disk error');
    jest.spyOn(fs, 'createWriteStream').mockImplementationOnce((file) => {
      fs.writeFileSync(file, 'partial');
      return new Writable({
        write: (_chunk, _encoding, done) => done(failure),
      }) as fs.WriteStream;
    });

    await expect(store()).resolves.toBe(failure);
    expect(fs.readdirSync(dir)).toHaveLength(0);
  });
});
