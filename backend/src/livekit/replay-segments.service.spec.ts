import { TestBed } from '@suites/unit';
import type { Mocked } from '@suites/doubles.jest';
import { Logger } from '@nestjs/common';
import { ConfigService } from '@nestjs/config';
import { promises as fs } from 'fs';
import * as os from 'os';
import * as path from 'path';
import { ReplaySegmentsService } from './replay-segments.service';
import { DatabaseService } from '@/database/database.service';
import { StorageService } from '@/storage/storage.service';
import { REPLAY_WORK_DIR } from './replay-passthrough.service';

const HOUR_MS = 60 * 60 * 1000;

function configMock(overrides: Record<string, string | undefined> = {}) {
  const config: Record<string, string | undefined> = {
    REPLAY_ORPHAN_SWEEP_ENABLED: 'true',
    REPLAY_ORPHAN_SWEEP_GRACE_HOURS: '24',
    ...overrides,
  };
  return { get: jest.fn((key: string) => config[key]) };
}

function oldStats(hours = 30) {
  return {
    size: 0,
    mtime: new Date(Date.now() - hours * HOUR_MS),
    ctime: new Date(),
  };
}

function youngStats(hours = 1) {
  return {
    size: 0,
    mtime: new Date(Date.now() - hours * HOUR_MS),
    ctime: new Date(),
  };
}

describe('ReplaySegmentsService', () => {
  let service: ReplaySegmentsService;
  let databaseService: Mocked<DatabaseService>;
  let storageService: Mocked<StorageService>;

  beforeEach(async () => {
    const { unit, unitRef } = await TestBed.solitary(ReplaySegmentsService)
      .mock(ConfigService)
      .final(configMock())
      .compile();

    service = unit;
    databaseService = unitRef.get(DatabaseService);
    storageService = unitRef.get(StorageService);

    databaseService.egressSession.findMany.mockResolvedValue([]);
    storageService.listSegmentDirectories.mockResolvedValue([]);
    storageService.getSegmentDirectoryStats.mockResolvedValue(oldStats());
    storageService.deleteSegmentDirectory.mockResolvedValue(undefined);
  });

  afterEach(() => {
    jest.clearAllMocks();
  });

  it('is constructed with config, database and storage', () => {
    expect(service).toBeDefined();
    expect(databaseService).toBeDefined();
    expect(storageService).toBeDefined();
  });

  describe('sweepOrphanedSegmentDirectories', () => {
    it('does not list or delete anything when disabled via REPLAY_ORPHAN_SWEEP_ENABLED=false', async () => {
      const { unit, unitRef } = await TestBed.solitary(ReplaySegmentsService)
        .mock(ConfigService)
        .final(configMock({ REPLAY_ORPHAN_SWEEP_ENABLED: 'false' }))
        .compile();

      const disabledStorage = unitRef.get(StorageService);

      await unit.sweepOrphanedSegmentDirectories();

      expect(disabledStorage.listSegmentDirectories).not.toHaveBeenCalled();
      expect(disabledStorage.deleteSegmentDirectory).not.toHaveBeenCalled();
    });

    it('does nothing when there are no segment directories', async () => {
      storageService.listSegmentDirectories.mockResolvedValue([]);

      await expect(
        service.sweepOrphanedSegmentDirectories(),
      ).resolves.toBeUndefined();

      expect(databaseService.egressSession.findMany).not.toHaveBeenCalled();
      expect(storageService.getSegmentDirectoryStats).not.toHaveBeenCalled();
      expect(storageService.deleteSegmentDirectory).not.toHaveBeenCalled();
    });

    it('deletes a directory older than the grace period with no active session', async () => {
      storageService.listSegmentDirectories.mockResolvedValue(['orphan-old']);
      storageService.getSegmentDirectoryStats.mockResolvedValue(oldStats(30));

      await service.sweepOrphanedSegmentDirectories();

      expect(storageService.getSegmentDirectoryStats).toHaveBeenCalledWith(
        'orphan-old',
      );
      expect(storageService.deleteSegmentDirectory).toHaveBeenCalledWith(
        'orphan-old',
        { recursive: true, force: true },
      );
    });

    it('queries active sessions once per sweep rather than per directory', async () => {
      storageService.listSegmentDirectories.mockResolvedValue([
        'orphan-a',
        'orphan-b',
        'orphan-c',
      ]);

      await service.sweepOrphanedSegmentDirectories();

      expect(databaseService.egressSession.findMany).toHaveBeenCalledTimes(1);
      expect(databaseService.egressSession.findMany).toHaveBeenCalledWith({
        where: { status: 'active' },
      });
      expect(storageService.deleteSegmentDirectory).toHaveBeenCalledTimes(3);
    });

    it('skips a directory referenced by an active session, exact-match only', async () => {
      storageService.listSegmentDirectories.mockResolvedValue([
        'session-1',
        'session-1-decoy',
      ]);
      databaseService.egressSession.findMany.mockResolvedValue([
        {
          id: 'active-1',
          egressId: 'egress-1',
          userId: 'user-1',
          roomName: 'room-1',
          channelId: 'channel-1',
          segmentPath: 'session-1',
          status: 'active',
          error: null,
          videoCodec: null,
          startedAt: new Date(),
          endedAt: null,
          createdAt: new Date(),
          updatedAt: new Date(),
        },
      ]);

      await service.sweepOrphanedSegmentDirectories();

      expect(storageService.getSegmentDirectoryStats).not.toHaveBeenCalledWith(
        'session-1',
      );
      expect(storageService.deleteSegmentDirectory).not.toHaveBeenCalledWith(
        'session-1',
        expect.anything(),
      );
      // A directory that merely shares a prefix is not protected.
      expect(storageService.deleteSegmentDirectory).toHaveBeenCalledWith(
        'session-1-decoy',
        { recursive: true, force: true },
      );
    });

    it('skips a directory younger than the grace period', async () => {
      storageService.listSegmentDirectories.mockResolvedValue(['young-dir']);
      storageService.getSegmentDirectoryStats.mockResolvedValue(youngStats(1));

      await service.sweepOrphanedSegmentDirectories();

      expect(storageService.deleteSegmentDirectory).not.toHaveBeenCalled();
    });

    it('honours REPLAY_ORPHAN_SWEEP_GRACE_HOURS', async () => {
      const { unit, unitRef } = await TestBed.solitary(ReplaySegmentsService)
        .mock(ConfigService)
        .final(configMock({ REPLAY_ORPHAN_SWEEP_GRACE_HOURS: '2' }))
        .compile();
      const customStorage = unitRef.get(StorageService);
      const customDb = unitRef.get(DatabaseService);

      customDb.egressSession.findMany.mockResolvedValue([]);
      customStorage.listSegmentDirectories.mockResolvedValue([
        'three-hours-old',
        'one-hour-old',
      ]);
      customStorage.getSegmentDirectoryStats
        .mockResolvedValueOnce(oldStats(3))
        .mockResolvedValueOnce(youngStats(1));
      customStorage.deleteSegmentDirectory.mockResolvedValue(undefined);

      await unit.sweepOrphanedSegmentDirectories();

      expect(customStorage.deleteSegmentDirectory).toHaveBeenCalledWith(
        'three-hours-old',
        { recursive: true, force: true },
      );
      expect(customStorage.deleteSegmentDirectory).not.toHaveBeenCalledWith(
        'one-hour-old',
        expect.anything(),
      );
    });

    it('skips the replay work directory even when old and unclaimed', async () => {
      storageService.listSegmentDirectories.mockResolvedValue([
        REPLAY_WORK_DIR,
        'orphan-old',
      ]);

      await service.sweepOrphanedSegmentDirectories();

      expect(storageService.getSegmentDirectoryStats).not.toHaveBeenCalledWith(
        REPLAY_WORK_DIR,
      );
      expect(storageService.deleteSegmentDirectory).not.toHaveBeenCalledWith(
        REPLAY_WORK_DIR,
        expect.anything(),
      );
      expect(storageService.deleteSegmentDirectory).toHaveBeenCalledWith(
        'orphan-old',
        { recursive: true, force: true },
      );
    });

    it('skips a directory when stat fails, without stopping the sweep', async () => {
      storageService.listSegmentDirectories.mockResolvedValue([
        'unstattable',
        'orphan-ok',
      ]);
      storageService.getSegmentDirectoryStats
        .mockRejectedValueOnce(new Error('ENOENT'))
        .mockResolvedValueOnce(oldStats(30));

      await service.sweepOrphanedSegmentDirectories();

      expect(storageService.deleteSegmentDirectory).not.toHaveBeenCalledWith(
        'unstattable',
        expect.anything(),
      );
      expect(storageService.deleteSegmentDirectory).toHaveBeenCalledWith(
        'orphan-ok',
        { recursive: true, force: true },
      );
    });

    it('continues sweeping the rest when one directory delete throws', async () => {
      storageService.listSegmentDirectories.mockResolvedValue([
        'orphan-a',
        'orphan-b',
      ]);
      storageService.deleteSegmentDirectory
        .mockRejectedValueOnce(new Error('disk error'))
        .mockResolvedValueOnce(undefined);

      await expect(
        service.sweepOrphanedSegmentDirectories(),
      ).resolves.toBeUndefined();

      expect(storageService.deleteSegmentDirectory).toHaveBeenCalledWith(
        'orphan-a',
        { recursive: true, force: true },
      );
      expect(storageService.deleteSegmentDirectory).toHaveBeenCalledWith(
        'orphan-b',
        { recursive: true, force: true },
      );
    });

    it('does not throw when listing segment directories fails', async () => {
      storageService.listSegmentDirectories.mockRejectedValue(
        new Error('segments root missing'),
      );

      await expect(
        service.sweepOrphanedSegmentDirectories(),
      ).resolves.toBeUndefined();

      expect(storageService.deleteSegmentDirectory).not.toHaveBeenCalled();
    });

    it('does not throw when querying active sessions fails', async () => {
      storageService.listSegmentDirectories.mockResolvedValue(['orphan-old']);
      databaseService.egressSession.findMany.mockRejectedValue(
        new Error('db down'),
      );

      await expect(
        service.sweepOrphanedSegmentDirectories(),
      ).resolves.toBeUndefined();

      expect(storageService.deleteSegmentDirectory).not.toHaveBeenCalled();
    });
  });

  describe('trimActiveSessions', () => {
    let root: string;
    let sessionDir: string;

    const name = (seq: number) => `c-${String(seq).padStart(6, '0')}.mkv`;

    /** Chunk rows (newest first, as queried) with their files on disk. */
    async function chunks(
      count: number,
      durationSeconds: (seq: number) => number | null = () => 30,
    ) {
      const rows: {
        id: string;
        seq: number;
        filename: string;
        durationSeconds: number | null;
      }[] = [];
      for (let seq = count - 1; seq >= 0; seq--) {
        await fs.writeFile(path.join(sessionDir, name(seq)), 'x');
        rows.push({
          id: `chunk-${seq}`,
          seq,
          filename: name(seq),
          durationSeconds: durationSeconds(seq),
        });
      }
      databaseService.replayChunk.findMany.mockResolvedValue(rows as never);
    }

    const onDisk = async () => (await fs.readdir(sessionDir)).sort();
    /** The rows the trim deleted by id (ended sessions' go by status). */
    const deletedIds = () =>
      databaseService.replayChunk.deleteMany.mock.calls.flatMap(
        ([args]) => (args?.where?.id as { in: string[] } | undefined)?.in ?? [],
      );

    beforeEach(async () => {
      root = await fs.mkdtemp(path.join(os.tmpdir(), 'replay-trim-'));
      sessionDir = path.join(root, 'session-1');
      await fs.mkdir(sessionDir);
      databaseService.egressSession.findMany.mockResolvedValue([
        { id: 'session-1', segmentPath: 'session-1' },
      ] as never);
      databaseService.replayChunk.deleteMany.mockResolvedValue({ count: 0 });
      storageService.resolveSegmentPath.mockImplementation((relative) =>
        path.join(root, relative),
      );
    });

    afterEach(() => fs.rm(root, { recursive: true, force: true }));

    it('is scheduled every 5 minutes', () => {
      expect(
        Reflect.getMetadata(
          // What @Cron sets; the package does not export the key
          'SCHEDULE_CRON_OPTIONS',
          ReplaySegmentsService.prototype.trimActiveSessions,
        ),
      ).toMatchObject({ cronTime: '*/5 * * * *' });
    });

    it('keeps about the newest 25 of 60 chunks of 30 s, files and rows', async () => {
      await chunks(60);
      // The chunk being written, and one not reported yet
      await fs.writeFile(path.join(sessionDir, `${name(60)}.part`), 'x');
      await fs.writeFile(path.join(sessionDir, name(61)), 'x');

      await service.trimActiveSessions();

      expect(await onDisk()).toEqual([
        ...Array.from({ length: 25 }, (_, i) => name(35 + i)),
        `${name(60)}.part`,
        name(61),
      ]);
      expect(deletedIds().sort()).toEqual(
        Array.from({ length: 35 }, (_, seq) => `chunk-${seq}`).sort(),
      );
    });

    it('deletes nothing from a share shorter than the buffer and margin', async () => {
      await chunks(25);

      await service.trimActiveSessions();

      expect(await onDisk()).toHaveLength(25);
      expect(deletedIds()).toEqual([]);
    });

    it('deletes finished chunks without a row from before the oldest kept', async () => {
      await chunks(60);
      // Chunks 3 and 40 lost their rows; 35 is the oldest kept
      const rows = await databaseService.replayChunk.findMany();
      databaseService.replayChunk.findMany.mockResolvedValue(
        rows.filter((r) => r.id !== 'chunk-3' && r.id !== 'chunk-40'),
      );
      await fs.writeFile(path.join(sessionDir, `${name(2)}.part`), 'x');

      await service.trimActiveSessions();

      const left = await onDisk();
      expect(left).not.toContain(name(3));
      expect(left).toContain(name(40));
      expect(left).toContain(`${name(2)}.part`);
    });

    it("deletes a chunk's index with it, and stray indexes from before", async () => {
      await chunks(60);
      const idx = (seq: number) => name(seq).replace('.mkv', '.idx');
      // Chunk 40 lost its row, chunk 3 too; 60 is being written
      const rows = await databaseService.replayChunk.findMany();
      databaseService.replayChunk.findMany.mockResolvedValue(
        rows.filter((r) => r.id !== 'chunk-3' && r.id !== 'chunk-40'),
      );
      await fs.rm(path.join(sessionDir, name(5)));
      for (const seq of [0, 3, 5, 35, 40, 60]) {
        await fs.writeFile(path.join(sessionDir, idx(seq)), 'x');
      }

      await service.trimActiveSessions();

      expect((await onDisk()).filter((f) => f.endsWith('.idx'))).toEqual([
        idx(35),
        idx(40),
        idx(60),
      ]);
    });

    it('deletes an index half-stored before the oldest kept chunk', async () => {
      await chunks(60);
      const tmp = (seq: number) =>
        `${name(seq).replace('.mkv', '.idx')}.0f8b2a4e-1c6d-4f2a-9b3e-5a7d8c9e0f11.tmp`;
      for (const seq of [2, 50]) {
        await fs.writeFile(path.join(sessionDir, tmp(seq)), 'x');
      }

      await service.trimActiveSessions();

      const left = await onDisk();
      expect(left).not.toContain(tmp(2));
      expect(left).toContain(tmp(50));
    });

    it('trims even when the rows of ended sessions cannot be deleted', async () => {
      await chunks(60);
      databaseService.replayChunk.deleteMany.mockImplementation(((args: {
        where: { session?: unknown };
      }) =>
        args.where.session
          ? Promise.reject(new Error('lock timeout'))
          : Promise.resolve({ count: 0 })) as never);

      await expect(service.trimActiveSessions()).resolves.toBeUndefined();

      expect(await onDisk()).not.toContain(name(0));
    });

    it('counts a chunk of unknown length as nothing, keeping more', async () => {
      await chunks(30, (seq) => (seq === 29 ? null : 30));

      await service.trimActiveSessions();

      expect(await onDisk()).toHaveLength(26);
    });

    it('never deletes outside the session directory', async () => {
      const outside = path.join(root, 'outside.mkv');
      await fs.writeFile(outside, 'x');
      databaseService.replayChunk.findMany.mockResolvedValue([
        { id: 'new', seq: 1, filename: name(1), durationSeconds: 800 },
        {
          id: 'bad',
          seq: 0,
          filename: '../outside.mkv',
          durationSeconds: 30,
        },
      ] as never);

      await service.trimActiveSessions();

      await expect(fs.readFile(outside, 'utf8')).resolves.toBe('x');
      expect(deletedIds()).toEqual(['bad']);
    });

    it('keeps the row of a file it could not delete', async () => {
      await chunks(27);
      // A directory in the chunk's place: rm (not recursive) refuses it
      await fs.rm(path.join(sessionDir, name(0)));
      await fs.mkdir(path.join(sessionDir, name(0)));

      await service.trimActiveSessions();

      expect(deletedIds()).toEqual(['chunk-1']);
    });

    it('warns once per session however many files fail', async () => {
      await chunks(27);
      for (const seq of [0, 1]) {
        await fs.rm(path.join(sessionDir, name(seq)));
        await fs.mkdir(path.join(sessionDir, name(seq)));
      }
      const warn = jest.spyOn(Logger.prototype, 'warn').mockImplementation();

      await service.trimActiveSessions();

      expect(warn).toHaveBeenCalledTimes(1);
      expect(warn.mock.calls[0][0]).toMatch(
        /^Failed to delete 2 replay chunks of session-1: .+/,
      );
      warn.mockRestore();
    });
  });
});
