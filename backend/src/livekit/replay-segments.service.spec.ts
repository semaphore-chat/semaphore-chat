import { TestBed } from '@suites/unit';
import type { Mocked } from '@suites/doubles.jest';
import { ConfigService } from '@nestjs/config';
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
});
