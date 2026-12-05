import { TestBed } from '@suites/unit';
import { ConfigService } from '@nestjs/config';
import { ConflictException, ServiceUnavailableException } from '@nestjs/common';
import { WebsocketService } from '@/websocket/websocket.service';
import { ServerEvents } from '@semaphore-chat/shared';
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
  let unitRef: any;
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
    const compiled = await TestBed.solitary(LivekitReplayService)
      .mock(EGRESS_CLIENT)
      .final(egressClient)
      .mock(ROOM_SERVICE_CLIENT)
      .final({ getParticipant: jest.fn() })
      .mock(ConfigService)
      .final({ get: jest.fn() })
      .compile();
    service = compiled.unit;
    unitRef = compiled.unitRef;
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

  it('stopReplayBuffer marks the session stopped, stops the recorder, then deletes the files', async () => {
    db.egressSession.findFirst.mockResolvedValue(session);
    const storage = unitRef.get(StorageService);
    const order: string[] = [];
    db.egressSession.update.mockImplementation(() => {
      order.push('row');
      return Promise.resolve({ ...session, status: 'stopped_by_user' });
    });
    passthrough.stopRecording.mockImplementation(() => {
      order.push('recorder');
      return Promise.resolve();
    });
    storage.deleteSegmentDirectory.mockImplementation(() => {
      order.push('files');
      return Promise.resolve();
    });

    await expect(service.stopReplayBuffer('user-1')).resolves.toMatchObject({
      sessionId: 'session-1',
      status: 'stopped',
    });

    expect(order).toEqual(['row', 'recorder', 'files']);
    expect(db.egressSession.update).toHaveBeenCalledWith({
      where: { id: 'session-1' },
      data: expect.objectContaining({ status: 'stopped_by_user' }),
    });
    expect(egressClient.stopEgress).not.toHaveBeenCalled();
  });

  it('endPassthroughSession closes an active session and tells the client', async () => {
    db.egressSession.findUnique.mockResolvedValue(session);
    db.egressSession.update.mockResolvedValue({
      ...session,
      status: 'failed',
    });

    await service.endPassthroughSession('session-1', 'failed', 'no track');

    expect(db.egressSession.update).toHaveBeenCalledWith({
      where: { id: 'session-1' },
      data: expect.objectContaining({ status: 'failed', error: 'no track' }),
    });
    expect(passthrough.stopRecording).toHaveBeenCalledWith('session-1');
    expect(unitRef.get(WebsocketService).sendToRoom).toHaveBeenCalledWith(
      expect.anything(),
      ServerEvents.REPLAY_BUFFER_FAILED,
      expect.objectContaining({ sessionId: 'session-1', error: 'no track' }),
    );
  });

  it('endPassthroughSession leaves composite and finished sessions alone', async () => {
    db.egressSession.findUnique.mockResolvedValueOnce({
      ...session,
      recording: 'composite',
    });
    await service.endPassthroughSession('session-1', 'stopped');
    db.egressSession.findUnique.mockResolvedValueOnce({
      ...session,
      status: 'stopped_by_user',
    });
    await service.endPassthroughSession('session-1', 'stopped');
    expect(db.egressSession.update).not.toHaveBeenCalled();
  });

  it('reconciles only composite sessions with the egress service', async () => {
    db.egressSession.findMany.mockResolvedValue([]);
    await service.reconcileEgressStatus();
    expect(db.egressSession.findMany).toHaveBeenCalledWith({
      where: { status: 'active', recording: 'composite' },
    });
    expect(egressClient.listEgress).not.toHaveBeenCalled();
  });

  it('start passes the 503 of a missing recorder through', async () => {
    jest
      .spyOn(service as any, 'findOwnTracksParticipant')
      .mockResolvedValue({ tracks: [] });
    db.egressSession.findFirst.mockResolvedValue(null);
    passthrough.recordingMode = 'passthrough';
    passthrough.start.mockRejectedValue(
      new ServiceUnavailableException('no recorder'),
    );
    await expect(
      service.startReplayBuffer({
        userId: 'user-1',
        channelId: 'channel-1',
        videoTrackId: 'TR_v',
      }),
    ).rejects.toThrow(ServiceUnavailableException);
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
