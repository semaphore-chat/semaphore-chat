import { Injectable, Logger } from '@nestjs/common';
import { ConfigService } from '@nestjs/config';
import { Cron } from '@nestjs/schedule';
import { DatabaseService } from '@/database/database.service';
import { StorageService } from '@/storage/storage.service';
import { FileStats } from '@/storage/interfaces/storage-provider.interface';
import { getErrorMessage } from '@/common/utils/error.utils';
import { REPLAY_WORK_DIR } from './replay-passthrough.service';

/**
 * Replay segment-directory lifecycle: the filesystem-first orphan sweep.
 *
 * Every other cleanup path starts from a session row (the stop path, a
 * recorder event, an ended share). None of them can catch a directory whose
 * row was wiped, whose event was missed, or whose one-time cleanup failed
 * after the row was already marked 'stopped'. This pass lists what is on
 * disk and deletes anything old enough and not claimed by an active session.
 */
@Injectable()
export class ReplaySegmentsService {
  private readonly logger = new Logger(ReplaySegmentsService.name);
  private readonly orphanSweepEnabled: boolean;
  private readonly orphanSweepGraceHours: number;

  constructor(
    private readonly configService: ConfigService,
    private readonly databaseService: DatabaseService,
    private readonly storageService: StorageService,
  ) {
    this.orphanSweepEnabled =
      this.configService.get<string>('REPLAY_ORPHAN_SWEEP_ENABLED') !== 'false';
    this.orphanSweepGraceHours = parseInt(
      this.configService.get<string>('REPLAY_ORPHAN_SWEEP_GRACE_HOURS') || '24',
      10,
    );

    this.logger.log('ReplaySegmentsService initialized');
    this.logger.log(
      `Orphan directory sweep: ${this.orphanSweepEnabled ? 'enabled' : 'disabled'} (grace: ${this.orphanSweepGraceHours}h)`,
    );
  }

  /**
   * Sweep segment directories on disk that have no matching active
   * `EgressSession` row.
   *
   * Runs hourly at :30. A directory must be older than
   * REPLAY_ORPHAN_SWEEP_GRACE_HOURS (default 24h) before it's eligible —
   * comfortably longer than any legitimate in-progress session — to avoid
   * racing a session that is starting up.
   */
  @Cron('30 * * * *')
  async sweepOrphanedSegmentDirectories(): Promise<void> {
    if (!this.orphanSweepEnabled) {
      this.logger.debug(
        'Orphaned segment directory sweep disabled via REPLAY_ORPHAN_SWEEP_ENABLED',
      );
      return;
    }

    try {
      const dirNames = await this.storageService.listSegmentDirectories();

      if (dirNames.length === 0) {
        this.logger.debug('No segment directories found to sweep');
        return;
      }

      // Query active sessions once per sweep, not per directory.
      const activeSessions = await this.databaseService.egressSession.findMany({
        where: { status: 'active' },
      });
      // segmentPath is stored as the flat sessionId directory name, the same
      // form readdir yields here — exact Set membership is correct.
      const activeSegmentPaths = new Set(
        activeSessions.map((session) => session.segmentPath),
      );

      const cutoffDate = new Date(
        Date.now() - this.orphanSweepGraceHours * 60 * 60 * 1000,
      );

      let deletedCount = 0;
      let skippedActiveCount = 0;
      let skippedYoungCount = 0;

      for (const dirName of dirNames) {
        // Snapshots and clip copies: tidied by ReplayPassthroughService
        // .sweepWork, which knows what is in use
        if (dirName === REPLAY_WORK_DIR) continue;
        if (activeSegmentPaths.has(dirName)) {
          skippedActiveCount++;
          continue;
        }

        let stats: FileStats;
        try {
          stats = await this.storageService.getSegmentDirectoryStats(dirName);
        } catch (error) {
          this.logger.debug(
            `Failed to stat segment directory ${dirName}, skipping: ${getErrorMessage(error)}`,
          );
          continue;
        }

        if (stats.mtime >= cutoffDate) {
          skippedYoungCount++;
          continue;
        }

        try {
          await this.storageService.deleteSegmentDirectory(dirName, {
            recursive: true,
            force: true,
          });
          deletedCount++;
        } catch (error) {
          this.logger.warn(
            `Failed to delete orphaned segment directory ${dirName}: ${getErrorMessage(error)}`,
          );
        }
      }

      const summary = `Swept ${deletedCount} orphaned segment directories (skipped ${skippedActiveCount} active, ${skippedYoungCount} young)`;
      if (deletedCount > 0) {
        this.logger.log(summary);
      } else {
        this.logger.debug(summary);
      }
    } catch (error) {
      this.logger.error(
        `Orphaned segment directory sweep failed: ${getErrorMessage(error)}`,
      );
    }
  }
}
