import { MAX_FILE_SIZE_BYTES } from '@/common/constants/storage-limits.constant';
import { IFileValidationStrategy } from './file-validation-strategy.interface';

/**
 * Validation strategy for message attachments
 * Supports images, videos, documents, and audio. Their one size limit is the
 * instance's "Max file size", checked by `StorageQuotaService.canUploadFile`.
 */
export class MessageAttachmentValidationStrategy implements IFileValidationStrategy {
  private readonly allowedMimeTypes = [
    // Images
    'image/jpeg',
    'image/jpg',
    'image/png',
    'image/gif',
    'image/webp',
    'image/svg+xml',
    // Videos
    'video/mp4',
    'video/webm',
    'video/ogg',
    'video/quicktime', // .mov
    'video/x-msvideo', // .avi
    // Documents
    'application/pdf',
    'application/msword', // .doc
    'application/vnd.openxmlformats-officedocument.wordprocessingml.document', // .docx
    'application/vnd.ms-excel', // .xls
    'application/vnd.openxmlformats-officedocument.spreadsheetml.sheet', // .xlsx
    'application/vnd.ms-powerpoint', // .ppt
    'application/vnd.openxmlformats-officedocument.presentationml.presentation', // .pptx
    'text/plain',
    'text/csv',
    // Archives
    'application/zip',
    'application/x-zip-compressed',
    'application/vnd.rar', // Official RAR MIME type (IANA registered)
    'application/x-rar-compressed', // Deprecated but still common
    'application/x-rar', // Alternative RAR type
    'application/rar', // Some systems use this
    'application/x-7z-compressed',
    'application/x-compressed',
    'application/gzip',
    'application/x-gzip',
    'application/x-tar',
    'application/x-bzip',
    'application/x-bzip2',
    // Audio
    'audio/mpeg', // .mp3
    'audio/wav',
    'audio/ogg',
    'audio/webm',
    'audio/aac',
    'audio/mp4', // .m4a (iPhone voice memos)
    'audio/x-m4a',
  ];

  getAllowedMimeTypes(): string[] {
    return this.allowedMimeTypes;
  }

  getMaxFileSize(): number {
    return MAX_FILE_SIZE_BYTES;
  }

  getValidationDescription(): string {
    return 'Images, videos, audio, documents and archives';
  }
}
