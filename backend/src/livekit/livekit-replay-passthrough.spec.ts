import { TestBed } from '@suites/unit';
import { ConfigService } from '@nestjs/config';
import {
  BadRequestException,
  ConflictException,
  ServiceUnavailableException,
} from '@nestjs/common';
import { promises as fs } from 'fs';
import { WebsocketService } from '@/websocket/websocket.service';
import { ServerEvents } from '@semaphore-chat/shared';
import { LivekitReplayService } from './livekit-replay.service';
import { DatabaseService } from '@/database/database.service';
import { StorageService } from '@/storage/storage.service';
import { PermissionsService } from '@/roles/permissions.service';
import { StorageQuotaService } from '@/storage-quota/storage-quota.service';
import { EGRESS_CLIENT } from './providers/egress-client.provider';
import { ROOM_SERVICE_CLIENT } from './providers/room-service.provider';
import {
  ClipAbandonedError,
  ReplayPassthroughService,
} from './replay-passthrough.service';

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
    db.egressSession.updateMany.mockImplementation(() => {
      order.push('row');
      return Promise.resolve({ count: 1 });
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
    expect(db.egressSession.updateMany).toHaveBeenCalledWith({
      where: { id: 'session-1', status: 'active' },
      data: expect.objectContaining({ status: 'stopped_by_user' }),
    });
    expect(egressClient.stopEgress).not.toHaveBeenCalled();
  });

  it('stopReplayBuffer leaves a session that ended meanwhile to the path that ended it', async () => {
    db.egressSession.findFirst.mockResolvedValue(session);
    db.egressSession.updateMany.mockResolvedValue({ count: 0 });
    await expect(service.stopReplayBuffer('user-1')).resolves.toMatchObject({
      status: 'stopped',
    });
    expect(passthrough.stopRecording).not.toHaveBeenCalled();
    expect(
      unitRef.get(StorageService).deleteSegmentDirectory,
    ).not.toHaveBeenCalled();
  });

  it('endPassthroughSession closes an active session and tells the client', async () => {
    db.egressSession.findUnique.mockResolvedValue(session);
    db.egressSession.updateMany.mockResolvedValue({ count: 1 });

    await service.endPassthroughSession('session-1', 'failed', 'no track');

    expect(db.egressSession.updateMany).toHaveBeenCalledWith({
      where: { id: 'session-1', status: 'active' },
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
    expect(db.egressSession.updateMany).not.toHaveBeenCalled();
  });

  it('endPassthroughSession run twice at once (two replicas) closes it once', async () => {
    db.egressSession.findUnique.mockResolvedValue(session);
    db.egressSession.updateMany
      .mockResolvedValueOnce({ count: 1 })
      .mockResolvedValueOnce({ count: 0 });
    await Promise.all([
      service.endPassthroughSession('session-1', 'stopped'),
      service.endPassthroughSession('session-1', 'stopped'),
    ]);
    expect(passthrough.stopRecording).toHaveBeenCalledTimes(1);
    expect(unitRef.get(WebsocketService).sendToRoom).toHaveBeenCalledTimes(1);
  });

  it('makes preview snapshots under the per-user lock', async () => {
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
    expect(passthrough.withSnapshotLock).toHaveBeenCalledWith(
      'user-1',
      expect.any(Function),
    );
  });

  describe('finalizePassthroughClip', () => {
    const data = {
      userId: 'user-1',
      sessionId: 'session-1',
      channelId: 'channel-1',
      destination: 'channel' as const,
      targetChannelId: 'channel-2',
      requestedDurationSeconds: 60,
      estimatedDurationSeconds: 60,
    };
    const clip = { clipId: 'clip-1', fileId: 'file-1' };
    let finalizeClip: jest.SpyInstance;
    beforeEach(() => {
      jest.spyOn(fs, 'rename').mockResolvedValue(undefined);
      finalizeClip = jest
        .spyOn(service as any, 'finalizeClip')
        .mockResolvedValue(clip);
      db.channel.findUnique.mockResolvedValue({ id: 'channel-2' });
    });
    afterEach(() => jest.restoreAllMocks());

    it('posts when the destination still allows it', async () => {
      await expect(
        service.finalizePassthroughClip(data, '/work/clips/job-1.mp4'),
      ).resolves.toEqual({ clip, notPosted: undefined });
      expect(finalizeClip).toHaveBeenCalledWith(
        expect.objectContaining({
          destination: 'channel',
          targetChannelId: 'channel-2',
        }),
      );
    });

    it('checks the destination again: refused since queueing, the clip goes to the library only', async () => {
      // banned, timed out or a permission removed while the clip was encoding
      unitRef
        .get(PermissionsService)
        .userHasChannelActions.mockResolvedValue(false);
      const result = await service.finalizePassthroughClip(
        data,
        '/work/clips/job-1.mp4',
      );
      expect(result.notPosted).toBe(
        "You don't have permission to post in that channel.",
      );
      expect(finalizeClip).toHaveBeenCalledWith(
        expect.objectContaining({ destination: 'library' }),
      );
      expect(
        unitRef.get(PermissionsService).userHasChannelActions,
      ).toHaveBeenCalledWith('user-1', 'channel-2', expect.any(Array));
    });

    it('a DM the user has left is refused too', async () => {
      db.directMessageGroupMember.findFirst.mockResolvedValue(null);
      const result = await service.finalizePassthroughClip(
        {
          ...data,
          destination: 'dm',
          targetChannelId: undefined,
          targetDirectMessageGroupId: 'dm-1',
        },
        '/work/clips/job-1.mp4',
      );
      expect(result.notPosted).toBeDefined();
      expect(finalizeClip).toHaveBeenCalledWith(
        expect.objectContaining({ destination: 'library' }),
      );
    });
  });

  it('a sync capture that gives up says the clip was cancelled', async () => {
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
      new ClipAbandonedError(
        'it took too long, so it was cancelled (nothing was saved or posted)',
      ),
    );
    const error = await service
      .captureReplay('user-1', {
        destination: 'library',
        durationMinutes: 1,
      } as any)
      .catch((e: unknown) => e);
    expect(error).toBeInstanceOf(BadRequestException);
    expect((error as Error).message).toContain('cancelled');
  });

  it('a download of an H.264 recording is copied in the request, not queued', async () => {
    db.egressSession.findFirst.mockResolvedValue({
      ...session,
      videoCodec: 'h264',
    });
    const snapshot = { snapshotId: 'snap-1', codec: 'h264' };
    passthrough.createSnapshot.mockResolvedValue(snapshot);
    passthrough.resolveRange.mockReturnValue({
      startSeconds: 0,
      endSeconds: 60,
    });
    passthrough.copyClipNow.mockResolvedValue('/work/clips/x.mp4');

    await expect(service.streamReplay('user-1', 1)).resolves.toBe(
      '/work/clips/x.mp4',
    );

    expect(passthrough.assertCanClip).toHaveBeenCalledWith('h264');
    expect(passthrough.copyClipNow).toHaveBeenCalledWith(snapshot, {
      startSeconds: 0,
      endSeconds: 60,
    });
    expect(passthrough.enqueueClip).not.toHaveBeenCalled();
    expect(passthrough.waitForClip).not.toHaveBeenCalled();
  });

  it('serves an H.264 preview as MP4 and a VP8 one as WebM', async () => {
    passthrough.getSnapshot.mockResolvedValueOnce({
      path: '/w/preview.mp4',
      codec: 'h264',
    });
    await expect(
      service.getPreviewSnapshotPath('user-1', 'snap-1'),
    ).resolves.toEqual({ path: '/w/preview.mp4', contentType: 'video/mp4' });
    // a snapshot from before H.264 has no codec
    passthrough.getSnapshot.mockResolvedValueOnce({ path: '/w/preview.webm' });
    await expect(
      service.getPreviewSnapshotPath('user-1', 'snap-1'),
    ).resolves.toEqual({ path: '/w/preview.webm', contentType: 'video/webm' });
  });

  it('start records the codec the share is published in', async () => {
    jest.spyOn(service as any, 'findOwnTracksParticipant').mockResolvedValue({
      tracks: [{ sid: 'TR_v', mimeType: 'video/H264' }],
    });
    db.egressSession.findFirst.mockResolvedValue(null);
    passthrough.recordingMode = 'passthrough';
    passthrough.start.mockResolvedValue({ ...session, videoCodec: 'h264' });
    await service.startReplayBuffer({
      userId: 'user-1',
      channelId: 'channel-1',
      videoTrackId: 'TR_v',
    });
    expect(passthrough.start).toHaveBeenCalledWith(
      expect.objectContaining({
        videoTrackId: 'TR_v',
        videoCodec: 'video/H264',
      }),
    );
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

    // by the session's codec before the snapshot, by the snapshot's after
    expect(passthrough.assertCanClip).toHaveBeenNthCalledWith(1, undefined);
    expect(passthrough.assertCanClip).toHaveBeenNthCalledWith(2, undefined);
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
