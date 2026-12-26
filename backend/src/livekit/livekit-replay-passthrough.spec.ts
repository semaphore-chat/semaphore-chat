import { TestBed } from '@suites/unit';
import { TrackType } from 'livekit-server-sdk';
import { ConfigService } from '@nestjs/config';
import {
  BadRequestException,
  ServiceUnavailableException,
  UnprocessableEntityException,
} from '@nestjs/common';
import { promises as fs } from 'fs';
import { EventEmitter2 } from '@nestjs/event-emitter';
import { ForbiddenException } from '@nestjs/common';
import { FfmpegService } from './ffmpeg.service';
import { WebsocketService } from '@/websocket/websocket.service';
import { ServerEvents } from '@semaphore-chat/shared';
import { LivekitReplayService } from './livekit-replay.service';
import { DatabaseService } from '@/database/database.service';
import { StorageService } from '@/storage/storage.service';
import { PermissionsService } from '@/roles/permissions.service';
import { StorageQuotaService } from '@/storage-quota/storage-quota.service';
import { ROOM_SERVICE_CLIENT } from './providers/room-service.provider';
import {
  ClipAbandonedError,
  ReplayPassthroughService,
} from './replay-passthrough.service';
import { SlotWaitTimeoutError } from '@/common/utils/process-slots.util';
import { ReplayBusyException } from './exceptions/replay-busy.exception';

/** The replay-recording branches of LivekitReplayService. */
describe('LivekitReplayService (passthrough recording)', () => {
  let service: LivekitReplayService;
  let db: any;
  let passthrough: any;
  let unitRef: any;
  const roomService = { getParticipant: jest.fn() };

  const session = {
    id: 'session-1',
    userId: 'user-1',
    egressId: 'egress-v3',
    channelId: 'channel-1',
    roomName: 'channel-1',
    status: 'active',
    segmentPath: 'session-1',
  };

  beforeEach(async () => {
    jest.clearAllMocks();
    const compiled = await TestBed.solitary(LivekitReplayService)
      .mock(ROOM_SERVICE_CLIENT)
      .final(roomService)
      .mock(ConfigService)
      .final({ get: jest.fn() })
      .compile();
    service = compiled.unit;
    unitRef = compiled.unitRef;
    db = unitRef.get(DatabaseService);
    passthrough = unitRef.get(ReplayPassthroughService);
    passthrough.withStartLock.mockImplementation(
      (_user: string, make: () => Promise<unknown>) => make(),
    );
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
    expect(db.replayChunk.deleteMany).toHaveBeenCalledWith({
      where: { sessionId: 'session-1' },
    });
    expect(db.egressSession.updateMany).toHaveBeenCalledWith({
      where: { id: 'session-1', status: 'active' },
      data: expect.objectContaining({ status: 'stopped_by_user' }),
    });
  });

  it('a voice leave stops only the recording of that channel', async () => {
    db.egressSession.findFirst.mockResolvedValue(null);

    await service.handleVoiceUserLeft({ userId: 'user-1', channelId: 'ch-1' });

    expect(db.egressSession.findFirst).toHaveBeenCalledWith({
      where: { userId: 'user-1', status: 'active', channelId: 'ch-1' },
    });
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
    expect(db.replayChunk.deleteMany).toHaveBeenCalledWith({
      where: { sessionId: 'session-1' },
    });
    expect(unitRef.get(WebsocketService).sendToRoom).toHaveBeenCalledWith(
      expect.anything(),
      ServerEvents.REPLAY_BUFFER_FAILED,
      expect.objectContaining({ sessionId: 'session-1', error: 'no track' }),
    );
  });

  it('endPassthroughSession leaves finished sessions alone', async () => {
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

  it('a download writes no preview and discards its snapshot', async () => {
    db.egressSession.findFirst.mockResolvedValue({
      ...session,
      videoCodec: 'h264',
    });
    const snapshot = { snapshotId: 'snap-1' };
    passthrough.createSnapshot.mockResolvedValue(snapshot);
    passthrough.copyClipNow.mockResolvedValue('/work/clips/x.mp4');

    await service.streamReplay('user-1', { durationMinutes: 1 });

    expect(passthrough.createSnapshot).toHaveBeenCalledWith(
      'user-1',
      expect.anything(),
      { preview: false },
    );
    expect(passthrough.discardSnapshot).toHaveBeenCalledWith(snapshot);
  });

  describe('a finished clip', () => {
    const data = {
      userId: 'user-1',
      sessionId: 'session-1',
      channelId: 'channel-1',
      destination: 'channel' as const,
      targetChannelId: 'channel-2',
      requestedDurationSeconds: 60,
      estimatedDurationSeconds: 60,
    };
    beforeEach(() => {
      jest.spyOn(fs, 'rename').mockResolvedValue(undefined);
      jest.spyOn(service as any, 'generateChecksum').mockResolvedValue('sum');
      db.channel.findUnique.mockResolvedValue({ id: 'channel-2' });
      unitRef.get(FfmpegService).getVideoDuration.mockResolvedValue(60);
      unitRef.get(StorageService).getFileStats.mockResolvedValue({ size: 10 });
      db.file.create.mockResolvedValue({ id: 'file-1' });
      db.replayClip.create.mockResolvedValue({ id: 'clip-1' });
    });
    afterEach(() => jest.restoreAllMocks());

    it('that cannot be posted (slow mode) is ready, with notPosted', async () => {
      unitRef
        .get(EventEmitter2)
        .emitAsync.mockRejectedValue(
          new ForbiddenException('Slowmode is enabled.'),
        );

      await expect(
        service.finalizePassthroughClip(data, '/work/clips/job-1.mp4'),
      ).resolves.toEqual({
        clip: expect.objectContaining({
          clipId: 'clip-1',
          messageId: undefined,
        }),
        notPosted: 'Slowmode is enabled.',
      });
    });

    it('in the same millisecond as another gets its own file', async () => {
      jest.spyOn(Date, 'now').mockReturnValue(1_700_000_000_000);
      const library = { ...data, destination: 'library' as const };

      await service.finalizePassthroughClip(library, '/work/clips/job-1.mp4');
      await service.finalizePassthroughClip(library, '/work/clips/job-2.mp4');

      const [a, b] = db.file.create.mock.calls.map(
        (call: any) => call[0].data.storagePath,
      );
      expect(a).not.toBe(b);
    });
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
        .mockResolvedValue({ clip });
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

  it('a sync capture that gives up says the clip was canceled', async () => {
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
        'it took too long, so it was canceled (nothing was saved or posted)',
      ),
    );
    const error = await service
      .captureReplay('user-1', {
        destination: 'library',
        durationMinutes: 1,
      } as any)
      .catch((e: unknown) => e);
    expect(error).toBeInstanceOf(BadRequestException);
    expect((error as Error).message).toContain('canceled');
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

    await expect(
      service.streamReplay('user-1', { durationMinutes: 1 }),
    ).resolves.toBe('/work/clips/x.mp4');

    expect(passthrough.copyClipNow).toHaveBeenCalledWith(snapshot, {
      startSeconds: 0,
      endSeconds: 60,
    });
    expect(passthrough.enqueueClip).not.toHaveBeenCalled();
    expect(passthrough.waitForClip).not.toHaveBeenCalled();
  });

  it('a trimmed download asks the snapshot for the requested range', async () => {
    db.egressSession.findFirst.mockResolvedValue({
      ...session,
      videoCodec: 'h264',
    });
    const snapshot = { snapshotId: 'snap-1', codec: 'h264' };
    passthrough.createSnapshot.mockResolvedValue(snapshot);
    passthrough.resolveRange.mockReturnValue({
      startSeconds: 10,
      endSeconds: 40,
    });
    passthrough.copyClipNow.mockResolvedValue('/work/clips/x.mp4');

    await service.streamReplay('user-1', {
      startSeconds: 10,
      endSeconds: 40,
    });

    expect(passthrough.resolveRange).toHaveBeenCalledWith(snapshot, {
      startSeconds: 10,
      endSeconds: 40,
    });
    expect(passthrough.copyClipNow).toHaveBeenCalledWith(snapshot, {
      startSeconds: 10,
      endSeconds: 40,
    });
  });

  it('a download from a preview cuts that snapshot and leaves it', async () => {
    db.egressSession.findFirst.mockResolvedValue({
      ...session,
      videoCodec: 'h264',
    });
    const snapshot = { snapshotId: 'snap-1', sessionId: 'session-1' };
    passthrough.getSnapshot.mockResolvedValue(snapshot);
    passthrough.resolveRange.mockReturnValue({
      startSeconds: 10,
      endSeconds: 40,
    });
    passthrough.copyClipNow.mockResolvedValue('/work/clips/x.mp4');

    await service.streamReplay('user-1', {
      startSeconds: 10,
      endSeconds: 40,
      snapshotId: 'snap-1',
    });

    expect(passthrough.getSnapshot).toHaveBeenCalledWith('user-1', 'snap-1');
    expect(passthrough.createSnapshot).not.toHaveBeenCalled();
    expect(passthrough.copyClipNow).toHaveBeenCalledWith(snapshot, {
      startSeconds: 10,
      endSeconds: 40,
    });
    expect(passthrough.discardSnapshot).not.toHaveBeenCalled();
  });

  it('a download refuses a preview of an earlier share', async () => {
    db.egressSession.findFirst.mockResolvedValue({
      ...session,
      videoCodec: 'h264',
    });
    passthrough.getSnapshot.mockResolvedValue({
      snapshotId: 'snap-1',
      sessionId: 'session-0',
    });

    await expect(
      service.streamReplay('user-1', {
        startSeconds: 10,
        endSeconds: 40,
        snapshotId: 'snap-1',
      }),
    ).rejects.toThrow('earlier screen share');

    expect(passthrough.copyClipNow).not.toHaveBeenCalled();
  });

  it('a download that finds every copy slot taken is a 503 "busy", not a 400', async () => {
    db.egressSession.findFirst.mockResolvedValue({
      ...session,
      videoCodec: 'h264',
    });
    passthrough.createSnapshot.mockResolvedValue({ codec: 'h264' });
    passthrough.resolveRange.mockReturnValue({
      startSeconds: 0,
      endSeconds: 60,
    });
    passthrough.copyClipNow.mockRejectedValue(new SlotWaitTimeoutError(60_000));

    const error = await service
      .streamReplay('user-1', { durationMinutes: 1 })
      .catch((e: unknown) => e);

    expect(error).toBeInstanceOf(ReplayBusyException);
    expect((error as ReplayBusyException).getStatus()).toBe(503);
    expect((error as ReplayBusyException).message).toBe(
      'Replay is busy, try again in a moment.',
    );
    expect((error as ReplayBusyException).retryAfterSeconds).toBeGreaterThan(0);
    // any other copy failure stays a 400
    passthrough.copyClipNow.mockRejectedValue(
      new Error('ffmpeg exited with 1'),
    );
    await expect(
      service.streamReplay('user-1', { durationMinutes: 1 }),
    ).rejects.toThrow(BadRequestException);
  });

  it('serves a preview as MP4', async () => {
    const release = jest.fn();
    passthrough.readSnapshot.mockResolvedValueOnce({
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

  describe('start with a codec the track does not have yet', () => {
    const tracks = (mimeType: string) => ({
      tracks: [{ sid: 'TR_v', type: TrackType.VIDEO, mimeType }],
    });
    const start = () =>
      service.startReplayBuffer({
        userId: 'user-1',
        channelId: 'channel-1',
        videoTrackId: 'TR_v',
      });

    beforeEach(() => {
      roomService.getParticipant.mockReset();
      db.egressSession.findFirst.mockResolvedValue(null);
      passthrough.start.mockResolvedValue(session);
    });

    it('starts anyway: the first chunk tells the codec', async () => {
      roomService.getParticipant.mockResolvedValue(tracks(''));
      await start();
      // Before the lock and again inside it: no retries in either
      expect(roomService.getParticipant).toHaveBeenCalledTimes(2);
      expect(passthrough.start).toHaveBeenCalledWith(
        expect.objectContaining({ videoCodec: '' }),
      );
    });

    it('a clip before the first chunk has no codec check to fail', async () => {
      db.egressSession.findFirst.mockResolvedValue({
        ...session,
        videoCodec: null,
      });
      const snapshot = { snapshotId: 'snap-1' };
      passthrough.createSnapshot.mockResolvedValue(snapshot);
      passthrough.resolveRange.mockReturnValue({
        startSeconds: 0,
        endSeconds: 60,
      });
      passthrough.copyClipNow.mockResolvedValue('/work/clips/x.mp4');
      await expect(
        service.streamReplay('user-1', { durationMinutes: 1 }),
      ).resolves.toBe('/work/clips/x.mp4');
    });

    it('refuses a known non-H.264 share with 422', async () => {
      roomService.getParticipant.mockResolvedValue(tracks('video/VP8'));
      const error = await start().catch((e: unknown) => e);
      expect(error).toBeInstanceOf(UnprocessableEntityException);
      expect((error as any).getResponse()).toMatchObject({
        errorCode: 'REPLAY_UNSUPPORTED_CODEC',
      });
      expect(passthrough.start).not.toHaveBeenCalled();
    });
  });

  it('start that waited for another is refused when its track is gone by then', async () => {
    passthrough.withStartLock.mockImplementation(
      (_user: string, make: () => Promise<unknown>) => {
        roomService.getParticipant.mockResolvedValue({ tracks: [] });
        return make();
      },
    );
    db.egressSession.findFirst.mockResolvedValue(session);
    roomService.getParticipant.mockResolvedValue({
      tracks: [{ sid: 'TR_v', type: TrackType.VIDEO, mimeType: 'video/h264' }],
    });

    await expect(
      service.startReplayBuffer({
        userId: 'user-1',
        channelId: 'channel-1',
        videoTrackId: 'TR_v',
      }),
    ).rejects.toThrow('You can only record your own tracks');

    // The newer recording is left running
    expect(db.egressSession.updateMany).not.toHaveBeenCalled();
    expect(passthrough.start).not.toHaveBeenCalled();
  });

  it('start records the codec the share is published in', async () => {
    jest.spyOn(service as any, 'findOwnTracksParticipant').mockResolvedValue({
      tracks: [{ sid: 'TR_v', mimeType: 'video/H264' }],
    });
    db.egressSession.findFirst.mockResolvedValue(null);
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

  it('start passes the 503 of a missing recorder through', async () => {
    jest
      .spyOn(service as any, 'findOwnTracksParticipant')
      .mockResolvedValue({ tracks: [] });
    db.egressSession.findFirst.mockResolvedValue(null);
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

  it('reports the buffer length in session info', async () => {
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
    });
  });

  it('capture-async queues a clip from the given snapshot', async () => {
    db.egressSession.findFirst.mockResolvedValue({
      ...session,
      videoCodec: 'h264',
    });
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
