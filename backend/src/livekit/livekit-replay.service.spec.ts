import { TestBed } from '@suites/unit';
import { promises as fs } from 'fs';
import * as os from 'os';
import * as path from 'path';
import { ConfigService } from '@nestjs/config';
import {
  BadRequestException,
  Logger,
  UnprocessableEntityException,
} from '@nestjs/common';
import { LivekitReplayService } from './livekit-replay.service';
import { DatabaseService } from '@/database/database.service';
import { StorageService } from '@/storage/storage.service';
import { WebsocketService } from '@/websocket/websocket.service';
import { ServerEvents } from '@semaphore-chat/shared';
import { PermissionsService } from '@/roles/permissions.service';
import { StorageQuotaService } from '@/storage-quota/storage-quota.service';
import { TrackType } from 'livekit-server-sdk';
import { ROOM_SERVICE_CLIENT } from './providers/room-service.provider';
import {
  ClipAbandonedError,
  ReplayPassthroughService,
} from './replay-passthrough.service';
import { ReplayClipFinalizeJobData } from '@/jobs/jobs.types';

describe('LivekitReplayService', () => {
  let service: LivekitReplayService;
  let unitRef: any;
  let db: any;
  let passthrough: any;
  const roomService = { getParticipant: jest.fn() };

  const session = {
    id: 'session-1',
    userId: 'user-1',
    egressId: 'recorder-session-1',
    channelId: 'channel-1',
    roomName: 'channel-1',
    status: 'active',
    segmentPath: 'session-1',
    videoCodec: 'h264',
  };
  const participant = {
    tracks: [
      { sid: 'TR_v', type: TrackType.VIDEO, mimeType: 'video/H264' },
      { sid: 'TR_a', type: TrackType.AUDIO, mimeType: 'audio/opus' },
    ],
  };

  async function compileService(config: Record<string, string> = {}) {
    const compiled = await TestBed.solitary(LivekitReplayService)
      .mock(ROOM_SERVICE_CLIENT)
      .final(roomService)
      .mock(ConfigService)
      .final({ get: jest.fn((key: string) => config[key]) })
      .compile();
    const instance = compiled.unit;
    const ref = compiled.unitRef;
    const p = ref.get(ReplayPassthroughService);
    p.withStartLock.mockImplementation(
      (_user: string, make: () => Promise<unknown>) => make(),
    );
    ref.get(PermissionsService).userHasChannelActions.mockResolvedValue(true);
    ref.get(StorageQuotaService).fitsQuota.mockResolvedValue(true);
    ref
      .get(StorageService)
      .resolveSegmentPath.mockImplementation((p: string) => `/segments/${p}`);
    p.bufferedSeconds.mockResolvedValue({
      seconds: 95.6,
      chunks: 4,
      startedAt: new Date(0),
    });
    return { instance, ref, db: ref.get(DatabaseService), p };
  }

  beforeEach(async () => {
    jest.clearAllMocks();
    roomService.getParticipant.mockResolvedValue(participant);
    const compiled = await compileService();
    service = compiled.instance;
    unitRef = compiled.ref;
    db = compiled.db;
    passthrough = compiled.p;
  });

  describe('startReplayBuffer', () => {
    const params = {
      userId: 'user-1',
      channelId: 'channel-1',
      videoTrackId: 'TR_v',
      audioTrackId: 'TR_a',
    };

    it('starts a recorder session with the published codec', async () => {
      db.egressSession.findFirst.mockResolvedValue(null);
      passthrough.start.mockResolvedValue(session);

      await expect(service.startReplayBuffer(params)).resolves.toEqual({
        sessionId: 'session-1',
        egressId: 'recorder-session-1',
        status: 'active',
      });
      expect(passthrough.start).toHaveBeenCalledWith(
        expect.objectContaining({
          userId: 'user-1',
          channelId: 'channel-1',
          videoTrackId: 'TR_v',
          audioTrackId: 'TR_a',
          videoCodec: 'video/H264',
        }),
      );
    });

    it('stops an existing active session first', async () => {
      db.egressSession.findFirst.mockResolvedValue(session);
      db.egressSession.updateMany.mockResolvedValue({ count: 1 });
      passthrough.start.mockResolvedValue(session);

      await service.startReplayBuffer(params);

      expect(db.egressSession.updateMany).toHaveBeenCalledWith({
        where: { id: 'session-1', status: 'active' },
        data: expect.objectContaining({ status: 'stopped_by_user' }),
      });
      expect(passthrough.start).toHaveBeenCalled();
    });

    it('refuses a known non-H.264 share with 422 REPLAY_UNSUPPORTED_CODEC', async () => {
      roomService.getParticipant.mockResolvedValue({
        tracks: [
          { sid: 'TR_v', type: TrackType.VIDEO, mimeType: 'video/VP8' },
          { sid: 'TR_a', type: TrackType.AUDIO, mimeType: 'audio/opus' },
        ],
      });

      const error = await service
        .startReplayBuffer(params)
        .catch((e: unknown) => e);
      expect(error).toBeInstanceOf(UnprocessableEntityException);
      expect((error as any).getResponse()).toMatchObject({
        errorCode: 'REPLAY_UNSUPPORTED_CODEC',
      });
      expect(passthrough.start).not.toHaveBeenCalled();
    });

    it('starts when the track codec is not listed yet', async () => {
      roomService.getParticipant.mockResolvedValue({
        tracks: [
          { sid: 'TR_v', type: TrackType.VIDEO, mimeType: '' },
          { sid: 'TR_a', type: TrackType.AUDIO, mimeType: 'audio/opus' },
        ],
      });
      db.egressSession.findFirst.mockResolvedValue(null);
      passthrough.start.mockResolvedValue(session);

      await service.startReplayBuffer(params);

      expect(passthrough.start).toHaveBeenCalledWith(
        expect.objectContaining({ videoCodec: '' }),
      );
    });

    it('passes the recorder 503 through', async () => {
      db.egressSession.findFirst.mockResolvedValue(null);
      const unavailable = new Error('no recorder');
      passthrough.start.mockRejectedValue(unavailable);
      await expect(service.startReplayBuffer(params)).rejects.toThrow(
        BadRequestException,
      );
    });

    describe('segment readiness check', () => {
      beforeEach(() => {
        jest.useFakeTimers({
          doNotFake: ['nextTick', 'setImmediate', 'queueMicrotask'],
        });
        db.egressSession.findFirst.mockResolvedValue(null);
        passthrough.start.mockResolvedValue(session);
        db.egressSession.findUnique.mockResolvedValue(null);
      });

      afterEach(() => {
        jest.useRealTimers();
      });

      it('runs 15 seconds after the buffer starts', async () => {
        await service.startReplayBuffer(params);
        expect(db.egressSession.findUnique).not.toHaveBeenCalled();

        await jest.advanceTimersByTimeAsync(15_000);

        expect(db.egressSession.findUnique).toHaveBeenCalled();
      });

      it('does not run after shutdown', async () => {
        await service.startReplayBuffer(params);

        service.onModuleDestroy();
        await jest.advanceTimersByTimeAsync(15_000);

        expect(db.egressSession.findUnique).not.toHaveBeenCalled();
      });

      it('a missing session directory is quiet, and the check retries until a chunk lands', async () => {
        const warn = jest
          .spyOn(Logger.prototype, 'warn')
          .mockImplementation(() => undefined);
        const storage = unitRef.get(StorageService);
        const websocket = unitRef.get(WebsocketService);
        db.egressSession.findUnique.mockResolvedValue({
          status: 'active',
          segmentPath: 'session-1',
        });
        storage.directoryExists.mockResolvedValue(false);

        await service.startReplayBuffer(params);
        await jest.advanceTimersByTimeAsync(15_000);

        expect(storage.directoryExists).toHaveBeenCalledWith(
          '/segments/session-1',
        );
        expect(warn).not.toHaveBeenCalled();
        expect(websocket.sendToRoom).not.toHaveBeenCalled();

        // Still warming up 10 s later.
        await jest.advanceTimersByTimeAsync(10_000);
        expect(storage.directoryExists).toHaveBeenCalledTimes(2);
        expect(warn).not.toHaveBeenCalled();

        // The recorder's first chunk created the directory: tell the user.
        storage.directoryExists.mockResolvedValue(true);
        storage.listFiles.mockResolvedValue(['chunk-00000.ts']);
        await jest.advanceTimersByTimeAsync(10_000);

        expect(websocket.sendToRoom).toHaveBeenCalledWith(
          'user:user-1',
          ServerEvents.EGRESS_SEGMENTS_READY,
          { sessionId: 'session-1', channelId: 'channel-1' },
        );

        // Found: the chain stops.
        await jest.advanceTimersByTimeAsync(10_000);
        expect(websocket.sendToRoom).toHaveBeenCalledTimes(1);
        warn.mockRestore();
      });

      it('stops retrying once the buffer is stopped', async () => {
        await service.startReplayBuffer(params);
        db.egressSession.findFirst.mockResolvedValue(session);
        db.egressSession.updateMany.mockResolvedValue({ count: 1 });
        await service.stopReplayBuffer('user-1');
        db.egressSession.findUnique.mockClear();

        await jest.advanceTimersByTimeAsync(30_000);

        expect(db.egressSession.findUnique).not.toHaveBeenCalled();
        expect(
          unitRef.get(WebsocketService).sendToRoom,
        ).not.toHaveBeenCalledWith(
          'user:user-1',
          ServerEvents.EGRESS_SEGMENTS_READY,
          expect.anything(),
        );
      });
    });
  });

  describe('capture and stream', () => {
    it('streams by copying the last N minutes', async () => {
      db.egressSession.findFirst.mockResolvedValue(session);
      const snapshot = { snapshotId: 'snap-1' };
      passthrough.createSnapshot.mockResolvedValue(snapshot);
      passthrough.resolveRange.mockReturnValue({
        startSeconds: 240,
        endSeconds: 300,
      });
      passthrough.copyClipNow.mockResolvedValue('/work/clips/x.mp4');

      await expect(
        service.streamReplay('user-1', { durationMinutes: 1 }),
      ).resolves.toBe('/work/clips/x.mp4');
      expect(passthrough.copyClipNow).toHaveBeenCalledWith(snapshot, {
        startSeconds: 240,
        endSeconds: 300,
      });
    });

    it('refuses a session known to be another codec', async () => {
      db.egressSession.findFirst.mockResolvedValue({
        ...session,
        videoCodec: 'vp8',
      });
      await expect(
        service.streamReplay('user-1', { durationMinutes: 1 }),
      ).rejects.toThrow(UnprocessableEntityException);
      expect(passthrough.createSnapshot).not.toHaveBeenCalled();
    });

    it('captures a clip through a replay-clip job and waits for it', async () => {
      db.egressSession.findFirst.mockResolvedValue(session);
      passthrough.createSnapshot.mockResolvedValue({
        snapshotId: 'snap-1',
        sessionId: 'session-1',
      });
      passthrough.resolveRange.mockReturnValue({
        startSeconds: 0,
        endSeconds: 60,
      });
      passthrough.enqueueClip.mockResolvedValue('job-1');
      passthrough.waitForClip.mockResolvedValue({ clipId: 'clip-1' });

      await expect(
        service.captureReplay('user-1', {
          destination: 'library',
          durationMinutes: 1,
        } as any),
      ).resolves.toEqual({ clipId: 'clip-1' });
      expect(passthrough.enqueueClip).toHaveBeenCalledWith(
        expect.objectContaining({
          range: { startSeconds: 0, endSeconds: 60 },
          finalize: expect.objectContaining({
            destination: 'library',
            requestedDurationSeconds: 60,
          }),
        }),
      );
    });

    it('says a synchronous clip was cancelled when it gives up', async () => {
      db.egressSession.findFirst.mockResolvedValue(session);
      passthrough.createSnapshot.mockResolvedValue({
        snapshotId: 'snap-1',
        sessionId: 'session-1',
      });
      passthrough.resolveRange.mockReturnValue({
        startSeconds: 0,
        endSeconds: 60,
      });
      passthrough.enqueueClip.mockResolvedValue('job-1');
      passthrough.waitForClip.mockRejectedValue(
        new ClipAbandonedError('it took too long'),
      );

      await expect(
        service.captureReplay('user-1', {
          destination: 'library',
          durationMinutes: 1,
        } as any),
      ).rejects.toThrow(/Try a shorter clip/);
    });

    it('queues an async clip', async () => {
      db.egressSession.findFirst.mockResolvedValue(session);
      passthrough.createSnapshot.mockResolvedValue({
        snapshotId: 'snap-1',
        sessionId: 'session-1',
      });
      passthrough.resolveRange.mockReturnValue({
        startSeconds: 10,
        endSeconds: 40,
      });
      passthrough.enqueueClip.mockResolvedValue('job-1');

      await expect(
        service.captureReplayAsync('user-1', {
          destination: 'library',
          startSeconds: 10,
          endSeconds: 40,
        } as any),
      ).resolves.toEqual({ jobId: 'job-1' });
    });

    it('has no active session answers 404', async () => {
      db.egressSession.findFirst.mockResolvedValue(null);
      await expect(
        service.streamReplay('user-1', { durationMinutes: 1 }),
      ).rejects.toThrow(/No active replay/);
    });
  });

  describe('preview', () => {
    it('makes a snapshot under the per-user lock', async () => {
      db.egressSession.findFirst.mockResolvedValue(session);
      passthrough.withSnapshotLock.mockImplementation(
        (_user: string, make: () => Promise<unknown>) => make(),
      );
      passthrough.createSnapshot.mockResolvedValue({
        snapshotId: 'snap-1',
        plan: { durationSeconds: 90 },
        startWallMs: 0,
      });

      await expect(service.createPreviewSnapshot('user-1')).resolves.toEqual({
        snapshotId: 'snap-1',
        durationSeconds: 90,
        bufferStartTime: new Date(0),
      });
    });

    it('serves a preview as MP4', async () => {
      const release = jest.fn();
      passthrough.readSnapshot.mockResolvedValue({
        snapshot: { dir: '/w', previewSize: 5 },
        release,
      });
      await expect(
        service.getPreviewSnapshot('user-1', 'snap-1'),
      ).resolves.toEqual({
        snapshotId: 'snap-1',
        dir: '/w',
        size: 5,
        contentType: 'video/mp4',
        release,
      });
    });
  });

  it('reports buffer length in session info', async () => {
    db.egressSession.findFirst.mockResolvedValue(session);
    await expect(service.getSessionInfo('user-1')).resolves.toEqual({
      hasActiveSession: true,
      sessionId: 'session-1',
      totalSegments: 4,
      totalDurationSeconds: 95,
      bufferStartTime: new Date(0),
      bufferEndTime: expect.any(Date),
    });
  });

  it('is inactive without a session', async () => {
    db.egressSession.findFirst.mockResolvedValue(null);
    await expect(service.getSessionInfo('user-1')).resolves.toEqual({
      hasActiveSession: false,
    });
  });

  it('finalizes a copied clip through the shared clip finalizer', async () => {
    const data = {
      userId: 'user-1',
      sessionId: 'session-1',
      channelId: 'channel-1',
      destination: 'library',
      requestedDurationSeconds: 60,
      estimatedDurationSeconds: 60,
    } as ReplayClipFinalizeJobData;
    const storage = unitRef.get(StorageService);
    storage.ensureDirectory.mockResolvedValue(undefined);
    jest
      .spyOn(service as any, 'finalizeClip')
      .mockResolvedValue({ clip: { clipId: 'clip-1' } });
    // The service's clips folder points at a temporary one: CI runs on the
    // runner host, where /app (the image's default) can't be created.
    const clipsRoot = await fs.mkdtemp(path.join(os.tmpdir(), 'replay-clips-'));
    (service as unknown as { clipsPath: string }).clipsPath = clipsRoot;
    const destination = path.join(clipsRoot, 'user-1');
    await fs.mkdir(destination, { recursive: true });
    const dir = await fs.mkdtemp(path.join(os.tmpdir(), 'replay-finalize-'));
    const source = path.join(dir, 'out.mp4');
    await fs.writeFile(source, 'mp4');

    await expect(
      service.finalizePassthroughClip(data, source),
    ).resolves.toMatchObject({ clip: { clipId: 'clip-1' } });
    await fs.rm(dir, { recursive: true, force: true });
    await fs.rm(clipsRoot, { recursive: true, force: true });
  });

  it('writes clips into replays inside FILE_UPLOAD_DEST when only that is set', async () => {
    const uploads = await fs.mkdtemp(path.join(os.tmpdir(), 'uploads-'));
    const { instance, ref } = await compileService({
      FILE_UPLOAD_DEST: uploads,
    });
    ref
      .get(StorageService)
      .ensureDirectory.mockImplementation(async (dir: string) => {
        await fs.mkdir(dir, { recursive: true });
      });
    interface FinalizeClipSpy {
      finalizeClip(params: {
        clipPath: string;
      }): Promise<{ clip: { clipId: string } }>;
    }
    const finalize = jest.spyOn(
      instance as unknown as FinalizeClipSpy,
      'finalizeClip',
    );
    finalize.mockResolvedValue({ clip: { clipId: 'clip-1' } });
    const dir = await fs.mkdtemp(path.join(os.tmpdir(), 'replay-source-'));
    const source = path.join(dir, 'out.mp4');
    await fs.writeFile(source, 'mp4');
    const data = {
      userId: 'user-1',
      sessionId: 'session-1',
      channelId: 'channel-1',
      destination: 'library',
      requestedDurationSeconds: 60,
      estimatedDurationSeconds: 60,
    } as ReplayClipFinalizeJobData;
    try {
      await expect(
        instance.finalizePassthroughClip(data, source),
      ).resolves.toMatchObject({ clip: { clipId: 'clip-1' } });
      const expectedDir = path.join(uploads, 'replays', 'user-1');
      const [finalizeParams] = finalize.mock.calls[0];
      expect(path.dirname(finalizeParams.clipPath)).toBe(expectedDir);
      expect(await fs.readdir(expectedDir)).toHaveLength(1);
    } finally {
      await fs.rm(dir, { recursive: true, force: true });
      await fs.rm(uploads, { recursive: true, force: true });
    }
  });

  it('does not save a download as a clip', async () => {
    await expect(
      service.finalizePassthroughClip(
        { destination: 'download' } as ReplayClipFinalizeJobData,
        '/tmp/out.mp4',
      ),
    ).rejects.toThrow(/download is not saved/);
  });
});
