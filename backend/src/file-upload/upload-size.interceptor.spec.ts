import { ExecutionContext, PayloadTooLargeException } from '@nestjs/common';
import { PassThrough } from 'stream';
import { of } from 'rxjs';
import type { StorageQuotaService } from '@/storage-quota/storage-quota.service';
import {
  MULTIPART_ALLOWANCE_BYTES,
  UploadSizeInterceptor,
} from './upload-size.interceptor';

describe('UploadSizeInterceptor', () => {
  const canUploadFile = jest.fn();
  const interceptor = new UploadSizeInterceptor({
    canUploadFile,
  } as unknown as StorageQuotaService);
  const handle = jest.fn(() => of('stored'));

  const request = (length?: number) =>
    Object.assign(new PassThrough(), {
      headers: length === undefined ? {} : { 'content-length': `${length}` },
      user: { id: 'u1' },
    });
  const run = (req: ReturnType<typeof request>) =>
    interceptor.intercept(
      {
        switchToHttp: () => ({ getRequest: () => req }),
      } as unknown as ExecutionContext,
      { handle },
    );

  beforeEach(() => {
    jest.clearAllMocks();
    canUploadFile.mockResolvedValue({ canUpload: true });
  });

  it('checks the length less the multipart allowance', async () => {
    await run(request(MULTIPART_ALLOWANCE_BYTES + 1000));
    expect(canUploadFile).toHaveBeenCalledWith('u1', 1000, true);
    expect(handle).toHaveBeenCalled();
  });

  it.each([undefined, MULTIPART_ALLOWANCE_BYTES])(
    'leaves a length of %s to the check of the file itself',
    async (length) => {
      await run(request(length));
      expect(canUploadFile).not.toHaveBeenCalled();
      expect(handle).toHaveBeenCalled();
    },
  );

  it('answers 413 once the body has been read', async () => {
    canUploadFile.mockResolvedValue({ canUpload: false, message: 'Too big' });
    const req = request(MULTIPART_ALLOWANCE_BYTES + 1000);
    let answered = false;
    const refused = run(req).finally(() => (answered = true));

    req.write('part');
    await new Promise(setImmediate);
    expect(answered).toBe(false);
    req.end();

    await expect(refused).rejects.toThrow(PayloadTooLargeException);
    expect(handle).not.toHaveBeenCalled();
  });
});
