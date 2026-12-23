import { Logger } from '@nestjs/common';
import { unlink } from 'fs/promises';

const logger = new Logger('UploadCleanup');

/**
 * Remove the temporary file of an upload that was not stored. A file that is
 * already gone is fine; any other failure is logged, never thrown.
 */
export async function removeUpload(path: string): Promise<void> {
  try {
    await unlink(path);
  } catch (error) {
    if ((error as NodeJS.ErrnoException).code === 'ENOENT') return;
    logger.warn(`Failed to remove upload ${path}: ${String(error)}`);
  }
}
