import {
  CallHandler,
  ExecutionContext,
  Injectable,
  NestInterceptor,
} from '@nestjs/common';
import { finished } from 'stream/promises';
import type { Observable } from 'rxjs';
import { StorageQuotaService } from '@/storage-quota/storage-quota.service';
import type { AuthenticatedRequest } from '@/types';
import { uploadRefused } from './upload-refused';

/**
 * What a multipart body holds besides the file: boundaries, part headers and
 * the text fields.
 */
export const MULTIPART_ALLOWANCE_BYTES = 64 * 1024;

/**
 * Refuses an upload that its Content-Length already shows to be over the size
 * limit or the user's quota, before anything is stored. The resource type is
 * in the body, so this applies only what holds for every type; the service
 * checks the file itself, which also covers a request without a length.
 *
 * The body is read and dropped before the answer: a client that is still
 * sending when the connection closes would see a reset, not the answer.
 *
 * List it before `FileInterceptor`.
 */
@Injectable()
export class UploadSizeInterceptor implements NestInterceptor {
  constructor(private readonly storageQuotaService: StorageQuotaService) {}

  async intercept(
    context: ExecutionContext,
    next: CallHandler,
  ): Promise<Observable<unknown>> {
    const request = context.switchToHttp().getRequest<AuthenticatedRequest>();
    const fileBytes =
      Number(request.headers['content-length']) - MULTIPART_ALLOWANCE_BYTES;
    // False for a missing length (NaN) too
    if (fileBytes > 0) {
      // The resource type isn't read yet: encrypted attachments may add a
      // little to the limit, and the service checks the exact one
      const check = await this.storageQuotaService.canUploadFile(
        request.user.id,
        fileBytes,
        true,
      );
      if (!check.canUpload) {
        request.resume();
        // A client that gives up has no answer to wait for
        await finished(request).catch(() => undefined);
        throw uploadRefused(check.message || 'Storage quota exceeded');
      }
    }
    return next.handle();
  }
}
