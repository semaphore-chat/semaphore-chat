import {
  CallHandler,
  ExecutionContext,
  Injectable,
  NestInterceptor,
} from '@nestjs/common';
import { ResourceType } from '@prisma/client';
import type { Request } from 'express';
import type { Observable } from 'rxjs';

/**
 * An encrypted attachment is stored as opaque bytes, so whatever type the
 * client declares is replaced before the type check sees it. List it after
 * `FileInterceptor`, which reads the body.
 */
@Injectable()
export class OpaqueUploadTypeInterceptor implements NestInterceptor {
  intercept(context: ExecutionContext, next: CallHandler): Observable<unknown> {
    const request = context.switchToHttp().getRequest<Request>();
    const file = request.file;
    const { resourceType } = (request.body ?? {}) as { resourceType?: unknown };
    if (file && resourceType === ResourceType.ENCRYPTED_ATTACHMENT) {
      file.mimetype = 'application/octet-stream';
    }
    return next.handle();
  }
}
