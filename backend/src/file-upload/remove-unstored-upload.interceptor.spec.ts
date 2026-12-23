import { CallHandler, ExecutionContext, Logger } from '@nestjs/common';
import * as fs from 'fs';
import * as os from 'os';
import * as path from 'path';
import { firstValueFrom, of, throwError } from 'rxjs';
import { RemoveUnstoredUploadInterceptor } from './remove-unstored-upload.interceptor';

describe('RemoveUnstoredUploadInterceptor', () => {
  const interceptor = new RemoveUnstoredUploadInterceptor();
  const refusal = new Error('refused');
  let dir: string;
  let filePath: string;
  let warn: jest.SpyInstance;

  const context = (file?: { path: string }) =>
    ({
      switchToHttp: () => ({ getRequest: () => ({ file }) }),
    }) as unknown as ExecutionContext;
  const succeeds: CallHandler = { handle: () => of('stored') };
  const fails: CallHandler = { handle: () => throwError(() => refusal) };

  beforeEach(() => {
    dir = fs.mkdtempSync(path.join(os.tmpdir(), 'remove-upload-'));
    filePath = path.join(dir, 'upload');
    fs.writeFileSync(filePath, 'x');
    warn = jest.spyOn(Logger.prototype, 'warn').mockImplementation();
  });

  afterEach(() => {
    jest.restoreAllMocks();
    fs.rmSync(dir, { recursive: true, force: true });
  });

  const run = (next: CallHandler, file?: { path: string }) =>
    firstValueFrom(interceptor.intercept(context(file), next));

  it('keeps the file when the handler succeeds', async () => {
    await expect(run(succeeds, { path: filePath })).resolves.toBe('stored');
    expect(fs.existsSync(filePath)).toBe(true);
  });

  it('removes the file and passes the error on', async () => {
    await expect(run(fails, { path: filePath })).rejects.toBe(refusal);
    expect(fs.existsSync(filePath)).toBe(false);
  });

  it('says nothing about a file that is already gone', async () => {
    fs.rmSync(filePath);
    await expect(run(fails, { path: filePath })).rejects.toBe(refusal);
    expect(warn).not.toHaveBeenCalled();
  });

  it('logs a failed removal and keeps the original error', async () => {
    // unlink refuses a directory
    await expect(run(fails, { path: dir })).rejects.toBe(refusal);
    expect(warn).toHaveBeenCalled();
  });

  it('passes the error on when there is no file', async () => {
    await expect(run(fails)).rejects.toBe(refusal);
  });
});
