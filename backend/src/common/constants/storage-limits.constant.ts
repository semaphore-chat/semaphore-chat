/** Storage limits, enforced by `PATCH /instance/settings` and on uploads. */
export const ONE_GIGABYTE = 1024 * 1024 * 1024;
export const ONE_MEGABYTE = 1024 * 1024;

/** Minimum default storage quota for new users. */
export const MIN_STORAGE_QUOTA_BYTES = ONE_GIGABYTE;

/** Smallest upload a user may be allowed to make. */
export const MIN_FILE_SIZE_BYTES = ONE_MEGABYTE;

/**
 * Highest "Max file size" an admin may set, and multer's hard limit: 2047 MB.
 * `File.size` is a 32-bit integer in the database, so 2 GB does not fit.
 */
export const MAX_FILE_SIZE_BYTES = 2047 * ONE_MEGABYTE;

/**
 * "Max file size" of a new instance. The same number is the column's default
 * in `schema.prisma`.
 */
export const DEFAULT_MAX_FILE_SIZE_BYTES = ONE_GIGABYTE;
