import { Injectable, Logger } from '@nestjs/common';
import { ConfigService } from '@nestjs/config';
import { Cron } from '@nestjs/schedule';
import { promises as fs } from 'fs';
import * as path from 'path';
import { EgressSession } from '@prisma/client';
import { DatabaseService } from '@/database/database.service';
import { StorageService } from '@/storage/storage.service';
import { FileStats } from '@/storage/interfaces/storage-provider.interface';
import { getErrorMessage } from '@/common/utils/error.utils';
import {
  REPLAY_WORK_DIR,
  SNAPSHOT_MAX_SECONDS,
} from './replay-passthrough.service';

/**
 * How much recorded media a running share keeps beyond what a snapshot can
 * cover: chunks a snapshot being built may still be about to link.
 */
const TRIM_MARGIN_SECONDS = 150;
/**
 * A finished chunk, or a chunk's index (`c-<seq>.idx`, whether or not the
 * chunk is finished), as the recorder writes them; or an index the backend
 * stopped half-way through storing (`c-<seq>.idx.<uuid>.tmp`).
 */
const CHUNK_FILE = /^c-(\d+)\.(mkv|idx|idx\.[0-9a-f-]{36}\.tmp)$/;
const indexName = (filename: string) => filename.replace(/\.mkv$/, '.idx');

/**
 * Replay segment lifecycle: trimming the chunks of running shares, and the
 * filesystem-first orphan sweep.
 *
 * For the sweep: every other cleanup path starts from a session row (the stop path, a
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
   * Delete the chunks of running shares that replay can no longer reach, so a
   * long share holds minutes on disk, not hours.
   *
   * A snapshot covers the newest SNAPSHOT_MAX_SECONDS of recorded media (gaps
   * in the recording don't count), so this counts the same way: chunk
   * durations, newest first, with no clock involved. Files a stored row names
   * are touched, and finished chunks without a row from before the oldest one
   * kept; never the chunk being written or one not yet reported.
   * Snapshots and clips keep their own links (or copies) elsewhere. Safe to
   * run on several replicas at once.
   */
  @Cron('*/5 * * * *')
  async trimActiveSessions(): Promise<void> {
    try {
      const sessions = await this.databaseService.egressSession.findMany({
        where: { status: 'active' },
      });
      for (const session of sessions) {
        try {
          await this.trimSession(session);
        } catch (error) {
          this.logger.warn(
            `Failed to trim replay chunks of ${session.id}: ${getErrorMessage(error)}`,
          );
        }
      }
    } catch (error) {
      this.logger.error(`Replay chunk trim failed: ${getErrorMessage(error)}`);
    }
    try {
      // Left by sessions that ended before their rows were deleted with them
      await this.databaseService.replayChunk.deleteMany({
        where: { session: { status: { not: 'active' } } },
      });
    } catch (error) {
      this.logger.warn(
        `Failed to delete the chunk rows of ended sessions: ${getErrorMessage(error)}`,
      );
    }
  }

  private async trimSession(session: EgressSession): Promise<void> {
    const rows = await this.databaseService.replayChunk.findMany({
      where: { sessionId: session.id },
      orderBy: { seq: 'desc' },
      select: { id: true, seq: true, filename: true, durationSeconds: true },
    });
    let newerSeconds = 0;
    const old = rows.filter((row) => {
      if (newerSeconds >= SNAPSHOT_MAX_SECONDS + TRIM_MARGIN_SECONDS) {
        return true;
      }
      // Unknown (recovered after a recorder crash): keep more, not less
      newerSeconds += row.durationSeconds ?? 0;
      return false;
    });
    if (old.length === 0) return;

    const dir = this.storageService.resolveSegmentPath(session.segmentPath);
    const removed: string[] = [];
    let failed = 0;
    let firstError = '';
    for (const row of old) {
      // Never outside the session's own directory
      if (path.basename(row.filename) === row.filename) {
        try {
          await fs.rm(path.join(dir, row.filename), { force: true });
          await fs.rm(path.join(dir, indexName(row.filename)), { force: true });
        } catch (error) {
          // The row stays, so the next run tries again
          failed++;
          firstError ||= getErrorMessage(error);
          continue;
        }
      }
      removed.push(row.id);
    }
    await this.databaseService.replayChunk.deleteMany({
      where: { id: { in: removed } },
    });
    // One line however many files failed, or a read-only disk floods the log
    // Files that lost their row (a missed recorder event, say), from before
    // the oldest chunk kept. Never one still being written (`.part`)
    const oldestKept = Math.min(
      ...rows.slice(0, rows.length - old.length).map((row) => row.seq),
    );
    const named = new Set(
      rows.flatMap((row) => [row.filename, indexName(row.filename)]),
    );
    for (const file of await fs.readdir(dir)) {
      const seq = CHUNK_FILE.exec(file)?.[1];
      if (seq === undefined || Number(seq) >= oldestKept || named.has(file)) {
        continue;
      }
      try {
        await fs.rm(path.join(dir, file), { force: true });
      } catch (error) {
        failed++;
        firstError ||= getErrorMessage(error);
      }
    }
    if (failed > 0) {
      this.logger.warn(
        `Failed to delete ${failed} replay chunks of ${session.id}: ${firstError}`,
      );
    }
    this.logger.debug(
      `Trimmed ${removed.length} replay chunks of ${session.id}`,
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
