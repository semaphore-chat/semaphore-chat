/**
 * Storage limits enforced by both `PATCH /instance/settings` and
 * `PATCH /storage/settings`, so the two endpoints can't accept values the
 * other refuses.
 */
export const ONE_GIGABYTE = 1024 * 1024 * 1024;
export const ONE_MEGABYTE = 1024 * 1024;

/** Minimum default storage quota for new users. */
export const MIN_STORAGE_QUOTA_BYTES = ONE_GIGABYTE;

/** Smallest upload a user may be allowed to make. */
export const MIN_FILE_SIZE_BYTES = ONE_MEGABYTE;

/** Largest upload a user may be allowed to make. */
export const MAX_FILE_SIZE_BYTES = ONE_GIGABYTE;

/** Per-MIME-type attachment caps. */
export const MAX_VIDEO_ATTACHMENT_BYTES = 500 * ONE_MEGABYTE;
export const MAX_IMAGE_ATTACHMENT_BYTES = 25 * ONE_MEGABYTE;
export const MAX_AUDIO_ATTACHMENT_BYTES = 50 * ONE_MEGABYTE;
export const MAX_DOCUMENT_ATTACHMENT_BYTES = 100 * ONE_MEGABYTE;

/**
 * The attachment size cap for a declared MIME type, chosen by its prefix.
 * Matching is case-sensitive, as the upload validators have always been:
 * anything not starting with `video/`, `image/` or `audio/` (including an
 * empty type) is a document.
 */
export function attachmentCapFor(mimeType: string): number {
  if (mimeType.startsWith('video/')) {
    return MAX_VIDEO_ATTACHMENT_BYTES;
  }
  if (mimeType.startsWith('image/')) {
    return MAX_IMAGE_ATTACHMENT_BYTES;
  }
  if (mimeType.startsWith('audio/')) {
    return MAX_AUDIO_ATTACHMENT_BYTES;
  }
  return MAX_DOCUMENT_ATTACHMENT_BYTES;
}
