import { TestBed } from '@suites/unit';
import { ConfigService } from '@nestjs/config';
import { ConflictException } from '@nestjs/common';
import { LivekitReplayService } from './livekit-replay.service';
import { DatabaseService } from '@/database/database.service';
import { StorageService } from '@/storage/storage.service';
import { PermissionsService } from '@/roles/permissions.service';
import { StorageQuotaService } from '@/storage-quota/storage-quota.service';
import { EGRESS_CLIENT } from './providers/egress-client.provider';
import { ROOM_SERVICE_CLIENT } from './providers/room-service.provider';
import { ReplayPassthroughService } from './replay-passthrough.service';

/** The passthrough branches of LivekitReplayService (REPLAY_RECORDING=passthrough). */
describe('LivekitReplayService (passthrough recording)', () => {
  let service: LivekitReplayService;
  let db: any;
  let passthrough: any;
  const egressClient = { stopEgress: jest.fn(), listEgress: jest.fn() };

  const session = {
    id: 'session-1',
    userId: 'user-1',
    egressId: 'egress-v3',
    channelId: 'channel-1',
    roomName: 'channel-1',
    status: 'active',
    segmentPath: 'session-1',
    recording: 'passthrough',
  };

  beforeEach(async () => {
    jest.clearAllMocks();
    const { unit, unitRef } = await TestBed.solitary(LivekitReplayService)
      .mock(EGRESS_CLIENT)
      .final(egressClient)
      .mock(ROOM_SERVICE_CLIENT)
      .final({ getParticipant: jest.fn() })
      .mock(ConfigService)
      .final({ get: jest.fn() })
      .compile();
    service = unit;
    db = unitRef.get(DatabaseService);
    passthrough = unitRef.get(ReplayPassthroughService);
    unitRef
      .get(PermissionsService)
      .userHasChannelActions.mockResolvedValue(true);
    unitRef.get(StorageQuotaService).fitsQuota.mockResolvedValue(true);
    unitRef
      .get(StorageService)
      .resolveSegmentPath.mockImplementation((p: string) => `/segments/${p}`);
  });

  it('ignores egress_ended of a rolled-over chunk', async () => {
    db.egressSession.findUnique.mockResolvedValue(null);
    passthrough.isChunkEgress.mockResolvedValue(true);

    await service.handleEgressEnded('egress-v2', 'stopped');

    expect(db.egressSession.update).not.toHaveBeenCalled();
  });

  it('stops every chunk when the anchor egress ends', async () => {
    db.egressSession.findUnique.mockResolvedValue(session);
    db.egressSession.update.mockResolvedValue({
      ...session,
      status: 'stopped',
    });

    await service.handleEgressEnded('egress-v3', 'stopped');

    expect(passthrough.stopRecording).toHaveBeenCalledWith('session-1');
  });

  it('stopReplayBuffer stops every chunk', async () => {
    db.egressSession.findFirst.mockResolvedValue(session);
    db.egressSession.update.mockResolvedValue({
      ...session,
      status: 'stopped',
    });
    egressClient.stopEgress.mockResolvedValue(undefined);

    await service.stopReplayBuffer('user-1');

    expect(passthrough.stopRecording).toHaveBeenCalledWith('session-1');
  });

  it('has no HLS playlist', async () => {
    db.egressSession.findFirst.mockResolvedValue(session);
    await expect(service.getPlaylistContent('user-1')).rejects.toThrow(
      ConflictException,
    );
  });

  it('reports the recording mode and buffer length in session info', async () => {
    db.egressSession.findFirst.mockResolvedValue(session);
    passthrough.bufferedSeconds.mockResolvedValue({
      seconds: 95.6,
      chunks: 4,
      startedAt: new Date(0),
    });
    await expect(service.getSessionInfo('user-1')).resolves.toMatchObject({
      hasActiveSession: true,
      sessionId: 'session-1',
      totalSegments: 4,
      totalDurationSeconds: 95,
      recording: 'passthrough',
    });
  });

  it('capture-async refuses a composite buffer', async () => {
    db.egressSession.findFirst.mockResolvedValue({
      ...session,
      recording: 'composite',
    });
    await expect(
      service.captureReplayAsync('user-1', {
        destination: 'library',
        durationMinutes: 1,
      } as any),
    ).rejects.toThrow(ConflictException);
    expect(passthrough.enqueueClip).not.toHaveBeenCalled();
  });

  it('capture-async queues a clip from the given snapshot', async () => {
    db.egressSession.findFirst.mockResolvedValue(session);
    const snapshot = { snapshotId: 'snap-1', sessionId: 'session-1' };
    passthrough.getSnapshot.mockResolvedValue(snapshot);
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
        snapshotId: 'snap-1',
      } as any),
    ).resolves.toEqual({ jobId: 'job-1' });

    expect(passthrough.assertWorkerRunning).toHaveBeenCalled();
    expect(passthrough.enqueueClip).toHaveBeenCalledWith({
      snapshot,
      range: { startSeconds: 10, endSeconds: 40 },
      finalize: expect.objectContaining({
        userId: 'user-1',
        sessionId: 'session-1',
        destination: 'library',
        requestedDurationSeconds: 30,
        estimatedDurationSeconds: 30,
      }),
    });
  });
});
