import { MAX_FILE_SIZE_BYTES } from '@/common/constants/storage-limits.constant';
import { IFileValidationStrategy } from './file-validation-strategy.interface';

/**
 * Validation strategy for a clip an app made itself. Its size limit is the
 * instance's "Max file size", checked by `StorageQuotaService.canUploadFile`;
 * its tracks and length are checked when it is registered as a clip
 * (`ClipUploadService`).
 */
export class ReplayClipValidationStrategy implements IFileValidationStrategy {
  getAllowedMimeTypes(): string[] {
    return ['video/mp4'];
  }

  getMaxFileSize(): number {
    return MAX_FILE_SIZE_BYTES;
  }

  getValidationDescription(): string {
    return 'MP4 video only';
  }
}
