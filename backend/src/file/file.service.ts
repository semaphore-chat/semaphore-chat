import { Injectable, Logger, NotFoundException } from '@nestjs/common';
import { DatabaseService } from '@/database/database.service';
import { Cron, CronExpression } from '@nestjs/schedule';
import { StorageService } from '@/storage/storage.service';
import { IStorageProvider } from '@/storage/interfaces/storage-provider.interface';
import { Prisma } from '@prisma/client';
import { isPrismaError } from '@/common/utils/prisma.utils';
import {
  releaseUnusedUploads,
  UNUSED_UPLOAD_AGE_MS,
  unusedUpload,
} from '@/common/utils/file-release.utils';

/** How many files one transaction of releaseUnusedUploads looks at. */
const UNUSED_UPLOAD_BATCH = 100;

@Injectable()
export class FileService {
  private readonly logger = new Logger(FileService.name);
  constructor(
    private readonly databaseService: DatabaseService,
    private readonly storageService: StorageService,
  ) {}

  async findOne(id: string) {
    try {
      return await this.databaseService.file.findUniqueOrThrow({
        where: { id, deletedAt: null },
      });
    } catch (error) {
      // findUniqueOrThrow rejects with P2025 (not `null`) for both a
      // genuinely-missing id AND a soft-deleted row (excluded by the
      // `deletedAt: null` filter above). Left unhandled, this was a raw
      // Prisma error bubbling past every controller's dead `if (!file)`
      // check — pre-existing bug, fixed here per repo testing policy.
      if (isPrismaError(error, 'P2025')) {
        throw new NotFoundException('File not found');
      }
      throw error;
    }
  }

  async markForDeletion(fileId: string, tx?: Prisma.TransactionClient) {
    try {
      const client = tx ?? this.databaseService;
      await client.file.update({
        where: { id: fileId },
        data: { deletedAt: new Date() },
      });
      this.logger.debug(`Marked file ${fileId} for deletion`);
    } catch (error) {
      this.logger.warn(`Failed to mark file ${fileId} for deletion:`, error);
      // Don't throw - we don't want to fail message updates if file is already deleted
    }
  }

  /**
   * Releases uploads that no message ever took: a client that crashed, lost
   * its connection or had its send refused. They would otherwise count against
   * the uploader's quota for good. The clean-up below then removes them.
   */
  @Cron(CronExpression.EVERY_DAY_AT_4AM)
  async releaseUnusedUploads() {
    const cutoff = new Date(Date.now() - UNUSED_UPLOAD_AGE_MS);
    let after = '';
    let released = 0;
    for (;;) {
      // Walks the primary key; each NOT EXISTS uses the fileId index of
      // MessageAttachment, the rest are small tables
      const rows = await this.databaseService.$queryRaw<{ id: string }[]>`
        SELECT f."id" FROM "File" f
        WHERE f."id" > ${after} AND ${unusedUpload(cutoff)}
        ORDER BY f."id" LIMIT ${UNUSED_UPLOAD_BATCH}`;
      if (rows.length === 0) break;
      const ids = rows.map((row) => row.id);
      released += await this.databaseService.$transaction((tx) =>
        releaseUnusedUploads(tx, ids, cutoff),
      );
      after = ids[ids.length - 1];
    }
    if (released > 0) {
      this.logger.log(`Released ${released} uploads that no message used`);
    }
  }

  @Cron(CronExpression.EVERY_10_MINUTES)
  async cleanupOldFiles() {
    this.logger.debug('Running cleanup of old files...');
    const deletedFiles = await this.databaseService.file.findMany({
      where: {
        deletedAt: { not: null },
      },
    });

    this.logger.debug(`Found ${deletedFiles.length} files to delete.`);

    for (const file of deletedFiles) {
      if (!file.storagePath) {
        continue;
      }

      try {
        // Per-record provider resolution: a mixed instance may have both
        // LOCAL and S3 rows awaiting physical deletion.
        const provider = this.storageService.getProvider(file.storageType);
        await this.cleanupObject(provider, file.storagePath);

        // Video thumbnails live under the same storageType as their parent
        // file. Best-effort: a missing/failed thumbnail delete must not
        // block removing the DB row.
        if (file.thumbnailPath) {
          await provider.deleteFile(file.thumbnailPath).catch((error) => {
            this.logger.warn(
              `Failed to clean up thumbnail for file ${file.id}: ${error}`,
            );
          });
        }

        // Quota was already decremented at soft-delete time (in FileUploadService.remove)
        await this.databaseService.file.delete({
          where: { id: file.id },
        });
      } catch (error) {
        // Log error but continue with next file
        this.logger.error(`Failed to delete file with ID ${file.id}:`, error);
      }
    }
  }

  private async cleanupObject(
    provider: IStorageProvider,
    key: string,
  ): Promise<void> {
    try {
      await provider.deleteFile(key);
      this.logger.debug(`Cleaned up file: ${key}`);
    } catch (error) {
      // Already gone (local storage; S3 deletes of a missing key succeed):
      // drop the row instead of retrying it forever.
      if ((error as NodeJS.ErrnoException)?.code === 'ENOENT') {
        this.logger.warn(`File ${key} was already missing`);
        return;
      }
      this.logger.warn(`Failed to clean up file ${key}: ${error}`);
      throw error;
    }
  }
}
