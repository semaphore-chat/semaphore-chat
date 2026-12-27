import { ONE_MEGABYTE } from '@/common/constants/storage-limits.constant';

/**
 * The largest encrypted upload an instance with `uploadLimitBytes` accepts:
 * the plaintext limit plus the 16-byte salt and a 16-byte tag for each started
 * MiB (an empty file is one chunk).
 */
export function encryptedAttachmentMaxBytes(uploadLimitBytes: number): number {
  const chunks = Math.max(1, Math.ceil(uploadLimitBytes / ONE_MEGABYTE));
  return uploadLimitBytes + 16 + 16 * chunks;
}
