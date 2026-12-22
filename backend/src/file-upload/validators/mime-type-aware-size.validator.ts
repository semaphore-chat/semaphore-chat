import { FileValidator } from '@nestjs/common';
import { attachmentCapFor } from '@/common/constants/storage-limits.constant';

/**
 * Custom file validator that applies different size limits based on MIME type
 * Used in controller decorators for basic upload validation
 */
export class MimeTypeAwareSizeValidator extends FileValidator<
  Record<string, never>
> {
  isValid(file?: Express.Multer.File): boolean {
    if (!file) {
      return false;
    }

    const maxSize = attachmentCapFor(file.mimetype);
    return file.size <= maxSize;
  }

  buildErrorMessage(file: Express.Multer.File): string {
    const maxSize = attachmentCapFor(file.mimetype);
    const maxSizeMB = (maxSize / 1024 / 1024).toFixed(2);
    const fileSizeMB = (file.size / 1024 / 1024).toFixed(2);

    return `File too large (${fileSizeMB}MB). Maximum allowed size for ${file.mimetype} is ${maxSizeMB}MB`;
  }
}
