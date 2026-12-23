import {
  CallHandler,
  ExecutionContext,
  Injectable,
  NestInterceptor,
} from '@nestjs/common';
import type { Request } from 'express';
import { catchError, from, mergeMap, Observable, throwError } from 'rxjs';
import { removeUpload } from './remove-upload.util';

/**
 * Removes the uploaded file when a pipe or the handler fails, so a refused
 * upload leaves no temporary file behind. List it after `FileInterceptor`.
 *
 * The handler must only fail while the file is not stored, which holds for
 * `FileUploadService.uploadFile`.
 */
@Injectable()
export class RemoveUnstoredUploadInterceptor implements NestInterceptor {
  intercept(context: ExecutionContext, next: CallHandler): Observable<unknown> {
    const { file } = context.switchToHttp().getRequest<Request>();
    return next
      .handle()
      .pipe(
        catchError((error: unknown) =>
          from(file ? removeUpload(file.path) : Promise.resolve()).pipe(
            mergeMap(() => throwError(() => error)),
          ),
        ),
      );
  }
}
