import { TestBed } from '@suites/unit';
import type { Mocked } from '@suites/doubles.jest';
import { ConfigService } from '@nestjs/config';
import { EventEmitter2 } from '@nestjs/event-emitter';
import { CLIP_MESSAGE_CREATE } from '@/common/events/clip-message.events';
import {
  BadRequestException,
  ForbiddenException,
  Logger,
  NotFoundException,
  ServiceUnavailableException,
} from '@nestjs/common';
import {
  LivekitReplayService,
  isEgressAlreadyEndedError,
} from './livekit-replay.service';
import { DatabaseService } from '@/database/database.service';
import { StorageService } from '@/storage/storage.service';
import { WebsocketService } from '@/websocket/websocket.service';
import { ServerEvents } from '@semaphore-chat/shared';
import { AudioCodec, EgressStatus, TwirpError } from 'livekit-server-sdk';
import { ThumbnailService } from '@/file/thumbnail.service';
import { MediaDimensionsService } from '@/file/media-dimensions.service';
import { FfmpegService } from './ffmpeg.service';
import { ReplaySegmentsService } from './replay-segments.service';
import { EGRESS_CLIENT } from './providers/egress-client.provider';
import { ROOM_SERVICE_CLIENT } from './providers/room-service.provider';
import { StorageQuotaService } from '@/storage-quota/storage-quota.service';
import { PermissionsService } from '@/roles/permissions.service';
import { RbacActions } from '@prisma/client';

/**
 * What livekit-server-sdk throws for a failed twirp call: `TwirpError(name =
 * HTTP status text, message = twirp msg, status, code)`. The messages are
 * livekit-server's (`pkg/service/egress.go`, `pkg/service/errors.go`).
 */
const cannotBeStopped = (status: string) =>
  new TwirpError(
    'Precondition Failed',
    `egress with status ${status} cannot be stopped`,
    412,
    'failed_precondition',
  );
const egressDoesNotExist = () =>
  new TwirpError('Not Found', 'egress does not exist', 404, 'not_found');
const requestTimedOut = () =>
  new TwirpError(
    'Request Timeout',
    'request timed out',
    408,
    'deadline_exceeded',
  );

describe('LivekitReplayService', () => {
  let service: LivekitReplayService;

  let databaseService: any;

  let storageService: any;

  let websocketService: any;

  let thumbnailService: any;

  let mediaDimensionsService: Mocked<MediaDimensionsService>;

  let ffmpegService: any;

  let replaySegmentsService: any;

  let eventEmitter: any;
  let permissionsService: any;
  let storageQuotaService: any;

  const mockEgressClient = {
    startTrackCompositeEgress: jest.fn(),
    stopEgress: jest.fn(),
    listEgress: jest.fn(),
  };

  const mockRoomServiceClient = {
    getParticipant: jest.fn(),
  };

  beforeEach(async () => {
    jest.clearAllMocks();

    const { unit, unitRef } = await TestBed.solitary(LivekitReplayService)
      .mock(EGRESS_CLIENT)
      .final(mockEgressClient)
      .mock(ROOM_SERVICE_CLIENT)
      .final(mockRoomServiceClient)
      .mock(ConfigService)
      .final({
        get: jest.fn().mockImplementation((key: string) => {
          const config: Record<string, string> = {
            LIVEKIT_URL: 'wss://test.livekit.io',
            LIVEKIT_API_KEY: 'test-api-key',
            LIVEKIT_API_SECRET: 'test-api-secret',
            REPLAY_SEGMENTS_PATH: '/app/storage/replay-segments',
            REPLAY_EGRESS_OUTPUT_PATH: '/out',
            REPLAY_CLIPS_PATH: '/app/uploads/replays',
            REPLAY_SEGMENT_CLEANUP_AGE_MINUTES: '20',
          };
          return config[key];
        }),
      })
      .compile();

    service = unit;
    databaseService = unitRef.get(DatabaseService);
    storageService = unitRef.get(StorageService);
    websocketService = unitRef.get(WebsocketService);

    thumbnailService = unitRef.get(ThumbnailService);
    mediaDimensionsService = unitRef.get(MediaDimensionsService);
    ffmpegService = unitRef.get(FfmpegService);
    replaySegmentsService = unitRef.get(ReplaySegmentsService);
    eventEmitter = unitRef.get(EventEmitter2);
    permissionsService = unitRef.get(PermissionsService);
    storageQuotaService = unitRef.get(StorageQuotaService);
    // Default: the user may post files in the target channel
    permissionsService.userHasChannelActions.mockResolvedValue(true);
    // Default: clips fit the user's storage quota
    unitRef.get(StorageQuotaService).fitsQuota.mockResolvedValue(true);

    // Set up default return values for StorageService
    storageService.getSegmentsPrefix.mockReturnValue(
      '/app/storage/replay-segments',
    );
    storageService.resolveSegmentPath.mockImplementation(
      (relativePath: string) => `/app/storage/replay-segments/${relativePath}`,
    );
  });

  afterEach(() => {
    jest.clearAllMocks();
  });

  it('should be defined', () => {
    expect(service).toBeDefined();
  });

  describe('startReplayBuffer', () => {
    const startParams = {
      userId: 'user-123',
      channelId: 'channel-456',
      videoTrackId: 'video-track-1',
      audioTrackId: 'audio-track-1',
    };

    beforeEach(() => {
      databaseService.egressSession.findFirst.mockResolvedValue(null);
      mockRoomServiceClient.getParticipant.mockResolvedValue({
        tracks: [
          { sid: 'video-track-1', type: 1 /* VIDEO */ },
          { sid: 'audio-track-1', type: 0 /* AUDIO */ },
        ],
      });
      mockEgressClient.startTrackCompositeEgress.mockResolvedValue({
        egressId: 'egress-123',
      });
      databaseService.egressSession.create.mockResolvedValue({
        id: 'session-1',
        egressId: 'egress-123',
        status: 'active',
      });
      storageService.deleteDirectory.mockResolvedValue(undefined);
    });

    describe('segment readiness check', () => {
      beforeEach(() => {
        jest.useFakeTimers({
          doNotFake: ['nextTick', 'setImmediate', 'queueMicrotask'],
        });
        databaseService.egressSession.findUnique.mockResolvedValue(null);
      });

      afterEach(() => {
        jest.useRealTimers();
      });

      it('runs 15 seconds after the buffer starts', async () => {
        await service.startReplayBuffer(startParams);
        expect(databaseService.egressSession.findUnique).not.toHaveBeenCalled();

        await jest.advanceTimersByTimeAsync(15_000);

        expect(databaseService.egressSession.findUnique).toHaveBeenCalled();
      });

      it('does not run after shutdown', async () => {
        await service.startReplayBuffer(startParams);

        service.onModuleDestroy();
        await jest.advanceTimersByTimeAsync(15_000);

        expect(databaseService.egressSession.findUnique).not.toHaveBeenCalled();
      });

      it('a missing session directory is quiet, and the check retries until a chunk lands', async () => {
        const warn = jest
          .spyOn(Logger.prototype, 'warn')
          .mockImplementation(() => undefined);
        databaseService.egressSession.findUnique.mockResolvedValue({
          status: 'active',
          segmentPath: 'session-1',
        });
        storageService.directoryExists.mockResolvedValue(false);

        await service.startReplayBuffer(startParams);
        warn.mockClear(); // the start's own warning about the default preset
        await jest.advanceTimersByTimeAsync(15_000);

        expect(storageService.directoryExists).toHaveBeenCalledWith(
          '/app/storage/replay-segments/session-1',
        );
        expect(warn).not.toHaveBeenCalled();
        expect(websocketService.sendToRoom).not.toHaveBeenCalled();

        // Still warming up 10 s later.
        await jest.advanceTimersByTimeAsync(10_000);
        expect(storageService.directoryExists).toHaveBeenCalledTimes(2);
        expect(warn).not.toHaveBeenCalled();

        // The recorder's first chunk created the directory: tell the user.
        storageService.directoryExists.mockResolvedValue(true);
        storageService.listFiles.mockResolvedValue(['chunk-0.webm']);
        await jest.advanceTimersByTimeAsync(10_000);

        expect(websocketService.sendToRoom).toHaveBeenCalledWith(
          'user:user-123',
          ServerEvents.EGRESS_SEGMENTS_READY,
          { sessionId: 'session-1', channelId: 'channel-456' },
        );

        // Found: the chain stops.
        await jest.advanceTimersByTimeAsync(10_000);
        expect(websocketService.sendToRoom).toHaveBeenCalledTimes(1);
        warn.mockRestore();
      });

      it('stops retrying once the buffer is stopped', async () => {
        databaseService.egressSession.findFirst.mockResolvedValue({
          id: 'session-1',
          userId: 'user-123',
          channelId: 'channel-456',
          egressId: 'egress-123',
          status: 'active',
          recording: 'composite',
          segmentPath: 'session-1',
        });
        databaseService.egressSession.update.mockResolvedValue({});
        mockEgressClient.stopEgress.mockResolvedValue({});
        storageService.deleteSegmentDirectory.mockResolvedValue(undefined);

        await service.startReplayBuffer(startParams);
        await service.stopReplayBuffer('user-123');
        databaseService.egressSession.findUnique.mockClear();

        await jest.advanceTimersByTimeAsync(30_000);

        expect(databaseService.egressSession.findUnique).not.toHaveBeenCalled();
        expect(websocketService.sendToRoom).not.toHaveBeenCalledWith(
          'user:user-123',
          ServerEvents.EGRESS_SEGMENTS_READY,
          expect.anything(),
        );
      });
    });

    it('should start new egress session', async () => {
      const result = await service.startReplayBuffer(startParams);

      expect(result.egressId).toBe('egress-123');
      expect(result.sessionId).toBe('session-1');
      expect(result.status).toBe('active');
      expect(mockEgressClient.startTrackCompositeEgress).toHaveBeenCalled();
      expect(databaseService.egressSession.create).toHaveBeenCalledWith(
        expect.objectContaining({
          data: expect.objectContaining({
            userId: 'user-123',
            channelId: 'channel-456',
            roomName: 'channel-456',
            egressId: 'egress-123',
            status: 'active',
          }),
        }),
      );
    });

    it('should stop existing session before starting new one', async () => {
      const existingSession = {
        id: 'old-session',
        egressId: 'old-egress-123',
        userId: 'user-123',
        status: 'active',
        segmentPath: 'old-session', // Relative path (just sessionId)
      };

      databaseService.egressSession.findFirst
        .mockResolvedValueOnce(existingSession) // For startReplayBuffer check
        .mockResolvedValueOnce(existingSession) // For stopReplayBuffer lookup
        .mockResolvedValueOnce(null); // After stop, for new start
      mockEgressClient.stopEgress.mockResolvedValue(undefined);
      databaseService.egressSession.update.mockResolvedValue({
        ...existingSession,
        status: 'stopped',
      });
      storageService.deleteSegmentDirectory.mockResolvedValue(undefined);

      await service.startReplayBuffer(startParams);

      expect(mockEgressClient.stopEgress).toHaveBeenCalledWith(
        'old-egress-123',
      );
      expect(databaseService.egressSession.update).toHaveBeenCalledWith(
        expect.objectContaining({
          where: { id: 'old-session' },
          data: expect.objectContaining({
            status: 'stopped_by_user',
          }),
        }),
      );
    });

    describe('when the previous session is dead or stuck', () => {
      const oldSession = {
        id: 'old-session',
        egressId: 'old-egress-123',
        userId: 'user-123',
        status: 'active',
        segmentPath: 'old-session',
      };

      beforeEach(() => {
        databaseService.egressSession.findFirst
          .mockResolvedValueOnce(oldSession) // startReplayBuffer's check
          .mockResolvedValueOnce(oldSession); // stopReplayBuffer's lookup
        databaseService.egressSession.update.mockResolvedValue({
          ...oldSession,
          status: 'stopped_by_user',
        });
        storageService.deleteSegmentDirectory.mockResolvedValue(undefined);
      });

      it.each(['EGRESS_ENDING', 'EGRESS_COMPLETE', 'EGRESS_ABORTED'])(
        'start succeeds when the old egress already ended (%s)',
        async (status) => {
          mockEgressClient.stopEgress.mockRejectedValue(
            cannotBeStopped(status),
          );

          const result = await service.startReplayBuffer(startParams);

          expect(result.sessionId).toBe('session-1');
          expect(databaseService.egressSession.update).toHaveBeenCalledWith(
            expect.objectContaining({
              where: { id: 'old-session' },
              data: expect.objectContaining({ status: 'stopped_by_user' }),
            }),
          );
          expect(mockEgressClient.startTrackCompositeEgress).toHaveBeenCalled();
        },
      );

      it('start still fails when the old egress is STARTING and its stop times out', async () => {
        // LiveKit hands back the underlying error for a STARTING/ACTIVE egress
        mockEgressClient.stopEgress.mockRejectedValue(requestTimedOut());

        await expect(service.startReplayBuffer(startParams)).rejects.toThrow(
          BadRequestException,
        );
        expect(databaseService.egressSession.update).not.toHaveBeenCalled();
        expect(
          mockEgressClient.startTrackCompositeEgress,
        ).not.toHaveBeenCalled();
      });

      it('start succeeds when the old row is closed between its lookup and the stop', async () => {
        // The webhook or the reconcile cron closes the row after start sees it but
        // before stopReplayBuffer looks it up again.
        databaseService.egressSession.findFirst
          .mockReset()
          .mockResolvedValue(null)
          .mockResolvedValueOnce(oldSession); // startReplayBuffer's check only

        const result = await service.startReplayBuffer(startParams);

        expect(result.sessionId).toBe('session-1');
        expect(mockEgressClient.stopEgress).not.toHaveBeenCalled();
        expect(mockEgressClient.startTrackCompositeEgress).toHaveBeenCalled();
      });
    });

    it('should use AAC audio codec (not Opus) for HLS/MPEG-TS compatibility', async () => {
      mockRoomServiceClient.getParticipant.mockResolvedValue({
        tracks: [
          {
            sid: 'video-track-1',
            type: 1, // TrackType.VIDEO
            width: 1920,
            height: 1080,
          },
          { sid: 'audio-track-1', type: 0 /* AUDIO */ },
        ],
      });

      await service.startReplayBuffer(startParams);

      expect(mockEgressClient.startTrackCompositeEgress).toHaveBeenCalledWith(
        'channel-456',
        expect.objectContaining({ segments: expect.any(Object) }),
        expect.objectContaining({
          encodingOptions: expect.objectContaining({
            audioCodec: AudioCodec.AAC,
          }),
        }),
      );
    });

    it.each([
      { width: 1280, height: 720, expectedKbps: 4608 },
      { width: 1920, height: 1080, expectedKbps: 10368 },
      { width: 2560, height: 1440, expectedKbps: 18432 },
      // clamped to the 3,000 kbps floor
      { width: 640, height: 360, expectedKbps: 3000 },
      // clamped to the 20,000 kbps ceiling
      { width: 3840, height: 2160, expectedKbps: 20000 },
      // 5245.44 rounds to an integer (the field is int32)
      { width: 1366, height: 768, expectedKbps: 5245 },
    ])(
      'sends $expectedKbps kbps to egress for $width x $height',
      async ({ width, height, expectedKbps }) => {
        mockRoomServiceClient.getParticipant.mockResolvedValue({
          tracks: [
            { sid: 'video-track-1', type: 1, width, height },
            { sid: 'audio-track-1', type: 0 /* AUDIO */ },
          ],
        });

        await service.startReplayBuffer(startParams);

        expect(mockEgressClient.startTrackCompositeEgress).toHaveBeenCalledWith(
          'channel-456',
          expect.objectContaining({ segments: expect.any(Object) }),
          expect.objectContaining({
            encodingOptions: expect.objectContaining({
              width,
              height,
              videoBitrate: expectedKbps,
              audioBitrate: 128,
            }),
          }),
        );
      },
    );

    it('should throw BadRequestException when egress client fails to start', async () => {
      mockEgressClient.startTrackCompositeEgress.mockRejectedValue(
        new Error('LiveKit connection failed'),
      );

      await expect(service.startReplayBuffer(startParams)).rejects.toThrow(
        BadRequestException,
      );
    });
  });

  describe('stopReplayBuffer', () => {
    it('should stop active egress session', async () => {
      const activeSession = {
        id: 'session-1',
        egressId: 'egress-123',
        userId: 'user-123',
        status: 'active',
        segmentPath: 'session-1', // Relative path
      };

      databaseService.egressSession.findFirst.mockResolvedValue(activeSession);
      mockEgressClient.stopEgress.mockResolvedValue(undefined);
      databaseService.egressSession.update.mockResolvedValue({
        ...activeSession,
        status: 'stopped',
      });
      storageService.deleteSegmentDirectory.mockResolvedValue(undefined);

      const result = await service.stopReplayBuffer('user-123');

      expect(result.sessionId).toBe('session-1');
      expect(result.egressId).toBe('egress-123');
      expect(result.status).toBe('stopped');
      expect(mockEgressClient.stopEgress).toHaveBeenCalledWith('egress-123');
      expect(databaseService.egressSession.update).toHaveBeenCalledWith(
        expect.objectContaining({
          where: { id: 'session-1' },
          data: expect.objectContaining({
            status: 'stopped_by_user',
          }),
        }),
      );
    });

    it('should throw NotFoundException when no active session', async () => {
      databaseService.egressSession.findFirst.mockResolvedValue(null);

      await expect(service.stopReplayBuffer('user-123')).rejects.toThrow(
        NotFoundException,
      );
    });

    it('should handle egress already stopped on LiveKit side', async () => {
      const activeSession = {
        id: 'session-1',
        egressId: 'egress-123',
        userId: 'user-123',
        status: 'active',
        segmentPath: 'session-1', // Relative path
      };

      databaseService.egressSession.findFirst.mockResolvedValue(activeSession);
      mockEgressClient.stopEgress.mockRejectedValue(egressDoesNotExist());
      databaseService.egressSession.update.mockResolvedValue({
        ...activeSession,
        status: 'stopped',
      });
      storageService.deleteSegmentDirectory.mockResolvedValue(undefined);

      // Should still succeed and update database
      const result = await service.stopReplayBuffer('user-123');
      expect(result.status).toBe('stopped');
      expect(databaseService.egressSession.update).toHaveBeenCalled();
    });

    it.each([
      'EGRESS_ENDING',
      'EGRESS_COMPLETE',
      'EGRESS_FAILED',
      'EGRESS_ABORTED',
      'EGRESS_LIMIT_REACHED',
    ])(
      'treats "egress with status %s cannot be stopped" as already ended and cleans up',
      async (status) => {
        const activeSession = {
          id: 'session-1',
          egressId: 'egress-123',
          userId: 'user-123',
          status: 'active',
          segmentPath: 'session-1',
        };

        databaseService.egressSession.findFirst.mockResolvedValue(
          activeSession,
        );
        // Zombie-active row: the egress already ended on the LiveKit side
        mockEgressClient.stopEgress.mockRejectedValue(cannotBeStopped(status));
        databaseService.egressSession.update.mockResolvedValue({
          ...activeSession,
          status: 'stopped_by_user',
        });
        storageService.deleteSegmentDirectory.mockResolvedValue(undefined);

        // Must not throw: the zombie row would block the next start
        const result = await service.stopReplayBuffer('user-123');
        expect(result.status).toBe('stopped');
        expect(databaseService.egressSession.update).toHaveBeenCalledWith(
          expect.objectContaining({
            where: { id: 'session-1' },
            data: expect.objectContaining({ status: 'stopped_by_user' }),
          }),
        );
      },
    );

    it('a STARTING egress whose stop fails still errors', async () => {
      databaseService.egressSession.findFirst.mockResolvedValue({
        id: 'session-1',
        egressId: 'egress-123',
        userId: 'user-123',
        status: 'active',
        segmentPath: 'session-1',
      });
      mockEgressClient.stopEgress.mockRejectedValue(requestTimedOut());

      await expect(service.stopReplayBuffer('user-123')).rejects.toThrow(
        BadRequestException,
      );
      expect(databaseService.egressSession.update).not.toHaveBeenCalled();
    });

    it('should throw BadRequestException for other egress stop failures', async () => {
      const activeSession = {
        id: 'session-1',
        egressId: 'egress-123',
        userId: 'user-123',
        status: 'active',
        segmentPath: 'session-1', // Relative path
      };

      databaseService.egressSession.findFirst.mockResolvedValue(activeSession);
      mockEgressClient.stopEgress.mockRejectedValue(
        new Error('Network timeout'),
      );

      await expect(service.stopReplayBuffer('user-123')).rejects.toThrow(
        BadRequestException,
      );
    });

    it('should cleanup segment directory after stopping', async () => {
      const activeSession = {
        id: 'session-1',
        egressId: 'egress-123',
        userId: 'user-123',
        status: 'active',
        segmentPath: 'session-1', // Relative path
      };

      databaseService.egressSession.findFirst.mockResolvedValue(activeSession);
      mockEgressClient.stopEgress.mockResolvedValue(undefined);
      databaseService.egressSession.update.mockResolvedValue({
        ...activeSession,
        status: 'stopped',
      });
      storageService.deleteSegmentDirectory.mockResolvedValue(undefined);

      await service.stopReplayBuffer('user-123');

      // Now uses deleteSegmentDirectory with relative path
      expect(storageService.deleteSegmentDirectory).toHaveBeenCalledWith(
        'session-1',
        { recursive: true, force: true },
      );
    });
  });

  describe('handleVoiceUserLeft', () => {
    it('should stop the replay buffer for the user who left voice', async () => {
      const activeSession = {
        id: 'session-1',
        egressId: 'egress-123',
        userId: 'user-123',
        status: 'active',
        segmentPath: 'session-1',
      };

      databaseService.egressSession.findFirst.mockResolvedValue(activeSession);
      mockEgressClient.stopEgress.mockResolvedValue(undefined);
      databaseService.egressSession.update.mockResolvedValue({
        ...activeSession,
        status: 'stopped',
      });
      storageService.deleteSegmentDirectory.mockResolvedValue(undefined);

      await service.handleVoiceUserLeft({
        userId: 'user-123',
        channelId: 'channel-1',
      });

      expect(mockEgressClient.stopEgress).toHaveBeenCalledWith('egress-123');
    });

    it('should swallow NotFoundException when user has no active session', async () => {
      databaseService.egressSession.findFirst.mockResolvedValue(null);

      await expect(
        service.handleVoiceUserLeft({
          userId: 'user-123',
          channelId: 'channel-1',
        }),
      ).resolves.toBeUndefined();
    });

    it('should not throw when stopping the buffer fails', async () => {
      const activeSession = {
        id: 'session-1',
        egressId: 'egress-123',
        userId: 'user-123',
        status: 'active',
        segmentPath: 'session-1',
      };

      databaseService.egressSession.findFirst.mockResolvedValue(activeSession);
      mockEgressClient.stopEgress.mockRejectedValue(
        new Error('Network timeout'),
      );

      await expect(
        service.handleVoiceUserLeft({
          userId: 'user-123',
          channelId: 'channel-1',
        }),
      ).resolves.toBeUndefined();
    });
  });

  describe('handleEgressEnded', () => {
    it('should update session status to stopped on success', async () => {
      const session = {
        id: 'session-1',
        userId: 'user-123',
        egressId: 'egress-123',
        channelId: 'channel-1',
        status: 'active',
        segmentPath: 'session-1', // Relative path
      };

      databaseService.egressSession.findUnique.mockResolvedValue(session);
      databaseService.egressSession.updateMany.mockResolvedValue({ count: 1 });
      storageService.deleteSegmentDirectory.mockResolvedValue(undefined);

      await service.handleEgressEnded('egress-123', 'stopped');

      expect(databaseService.egressSession.updateMany).toHaveBeenCalledWith(
        expect.objectContaining({
          where: { id: 'session-1', status: 'active' },
          data: expect.objectContaining({
            status: 'stopped',
          }),
        }),
      );
    });

    it('should update session status to failed on error', async () => {
      const session = {
        id: 'session-1',
        userId: 'user-123',
        egressId: 'egress-123',
        channelId: 'channel-1',
        status: 'active',
        segmentPath: 'session-1', // Relative path
      };

      databaseService.egressSession.findUnique.mockResolvedValue(session);
      databaseService.egressSession.updateMany.mockResolvedValue({ count: 1 });
      storageService.deleteSegmentDirectory.mockResolvedValue(undefined);

      await service.handleEgressEnded(
        'egress-123',
        'failed',
        'Network timeout',
      );

      expect(databaseService.egressSession.updateMany).toHaveBeenCalledWith(
        expect.objectContaining({
          where: { id: 'session-1', status: 'active' },
          data: expect.objectContaining({
            status: 'failed',
            error: 'Network timeout',
          }),
        }),
      );
    });

    it('should handle session not found', async () => {
      databaseService.egressSession.findUnique.mockResolvedValue(null);

      // Should not throw, just log warning
      await expect(
        service.handleEgressEnded('unknown-egress', 'stopped'),
      ).resolves.toBeUndefined();
    });

    it('should skip update if session already stopped', async () => {
      const session = {
        id: 'session-1',
        userId: 'user-123',
        egressId: 'egress-123',
        status: 'stopped', // Already stopped
      };

      databaseService.egressSession.findUnique.mockResolvedValue(session);

      await service.handleEgressEnded('egress-123', 'stopped');

      // Should not call update
      expect(databaseService.egressSession.updateMany).not.toHaveBeenCalled();
    });

    it('does nothing more when another path ended the session meanwhile', async () => {
      databaseService.egressSession.findUnique.mockResolvedValue({
        id: 'session-1',
        userId: 'user-123',
        egressId: 'egress-123',
        channelId: 'channel-1',
        status: 'active',
        segmentPath: 'session-1',
      });
      // the conditional update finds it no longer active
      databaseService.egressSession.updateMany.mockResolvedValue({ count: 0 });

      await service.handleEgressEnded('egress-123', 'stopped');

      expect(storageService.deleteSegmentDirectory).not.toHaveBeenCalled();
      expect(websocketService.sendToRoom).not.toHaveBeenCalled();
    });

    it('should send REPLAY_BUFFER_FAILED websocket event on failure', async () => {
      const session = {
        id: 'session-1',
        userId: 'user-123',
        egressId: 'egress-123',
        channelId: 'channel-1',
        status: 'active',
        segmentPath: 'session-1', // Relative path
      };

      databaseService.egressSession.findUnique.mockResolvedValue(session);
      databaseService.egressSession.updateMany.mockResolvedValue({ count: 1 });
      storageService.deleteSegmentDirectory.mockResolvedValue(undefined);

      await service.handleEgressEnded('egress-123', 'failed', 'Codec error');

      expect(websocketService.sendToRoom).toHaveBeenCalledWith(
        'user:user-123',
        ServerEvents.REPLAY_BUFFER_FAILED,
        expect.objectContaining({
          sessionId: 'session-1',
          egressId: 'egress-123',
          channelId: 'channel-1',
          error: 'Codec error',
        }),
      );
    });

    it('should send REPLAY_BUFFER_STOPPED websocket event on success', async () => {
      const session = {
        id: 'session-1',
        userId: 'user-123',
        egressId: 'egress-123',
        channelId: 'channel-1',
        status: 'active',
        segmentPath: 'session-1', // Relative path
      };

      databaseService.egressSession.findUnique.mockResolvedValue(session);
      databaseService.egressSession.updateMany.mockResolvedValue({ count: 1 });
      storageService.deleteSegmentDirectory.mockResolvedValue(undefined);

      await service.handleEgressEnded('egress-123', 'stopped');

      expect(websocketService.sendToRoom).toHaveBeenCalledWith(
        'user:user-123',
        ServerEvents.REPLAY_BUFFER_STOPPED,
        expect.objectContaining({
          sessionId: 'session-1',
          egressId: 'egress-123',
          channelId: 'channel-1',
        }),
      );
    });

    it('should cleanup segment directory after handling', async () => {
      const session = {
        id: 'session-1',
        userId: 'user-123',
        egressId: 'egress-123',
        channelId: 'channel-1',
        status: 'active',
        segmentPath: 'session-1', // Relative path
      };

      databaseService.egressSession.findUnique.mockResolvedValue(session);
      databaseService.egressSession.updateMany.mockResolvedValue({ count: 1 });
      storageService.deleteSegmentDirectory.mockResolvedValue(undefined);

      await service.handleEgressEnded('egress-123', 'stopped');

      // Now uses deleteSegmentDirectory with relative path
      expect(storageService.deleteSegmentDirectory).toHaveBeenCalledWith(
        'session-1',
        { recursive: true, force: true },
      );
    });
  });

  describe('getSessionInfo', () => {
    it('should return session info for active session with segments', async () => {
      const session = {
        id: 'session-1',
        egressId: 'egress-123',
        status: 'active',
        segmentPath: 'session-1', // Relative path
        startedAt: new Date('2025-01-01'),
      };

      databaseService.egressSession.findFirst.mockResolvedValue(session);
      // Segment listing/filtering is delegated to ReplaySegmentsService
      replaySegmentsService.listCompleteSegments.mockResolvedValue([
        {
          filename: '2025-01-01T000000-segment_00000.ts',
          sequence: 0,
          path: '/app/storage/replay-segments/session-1/2025-01-01T000000-segment_00000.ts',
        },
        {
          filename: '2025-01-01T000010-segment_00001.ts',
          sequence: 1,
          path: '/app/storage/replay-segments/session-1/2025-01-01T000010-segment_00001.ts',
        },
      ]);

      const result = await service.getSessionInfo('user-123');

      expect(result.hasActiveSession).toBe(true);
      expect(result.sessionId).toBe('session-1');
      expect(result.totalSegments).toBe(2);
      expect(result.totalDurationSeconds).toBe(20); // 2 segments * 10 seconds
      // Verify resolveSegmentPath was called with relative path
      expect(storageService.resolveSegmentPath).toHaveBeenCalledWith(
        'session-1',
      );
    });

    it('should return inactive status when no session', async () => {
      databaseService.egressSession.findFirst.mockResolvedValue(null);

      const result = await service.getSessionInfo('user-123');

      expect(result.hasActiveSession).toBe(false);
      expect(result.sessionId).toBeUndefined();
    });

    it('should handle empty segment directory', async () => {
      const session = {
        id: 'session-1',
        status: 'active',
        segmentPath: 'session-1', // Relative path
        startedAt: new Date('2025-01-01'),
      };

      databaseService.egressSession.findFirst.mockResolvedValue(session);
      replaySegmentsService.listCompleteSegments.mockResolvedValue([]);

      const result = await service.getSessionInfo('user-123');

      expect(result.hasActiveSession).toBe(true);
      expect(result.totalSegments).toBe(0);
      expect(result.totalDurationSeconds).toBe(0);
    });

    it('should heal a stranded session and report it active when LiveKit says the egress is still running', async () => {
      const staleSession = {
        id: 'session-1',
        userId: 'user-123',
        channelId: 'channel-1',
        egressId: 'egress-123',
        status: 'stopped',
        error: null,
        segmentPath: 'session-1',
        startedAt: new Date(Date.now() - 10 * 60 * 1000),
        endedAt: new Date(Date.now() - 60 * 1000),
      };

      databaseService.egressSession.findFirst
        .mockResolvedValueOnce(null) // active-session lookup misses
        .mockResolvedValueOnce(staleSession); // most-recent session lookup
      mockEgressClient.listEgress.mockResolvedValue([
        { status: EgressStatus.EGRESS_ACTIVE },
      ]);
      databaseService.egressSession.updateMany.mockResolvedValue({ count: 1 });
      replaySegmentsService.listCompleteSegments.mockResolvedValue([
        {
          filename: '2025-01-01T000000-segment_00000.ts',
          sequence: 0,
          path: '/app/storage/replay-segments/session-1/2025-01-01T000000-segment_00000.ts',
        },
      ]);

      const result = await service.getSessionInfo('user-123');

      // The Custom Trim modal stays alive instead of showing "no session"
      expect(result.hasActiveSession).toBe(true);
      expect(result.sessionId).toBe('session-1');
      expect(result.totalSegments).toBe(1);
      expect(databaseService.egressSession.updateMany).toHaveBeenCalledWith({
        where: { id: 'session-1', status: 'stopped' },
        data: { status: 'active', endedAt: null, error: null },
      });
    });

    it('should emit the missed stop event and report inactive when the egress is genuinely gone', async () => {
      const staleSession = {
        id: 'session-1',
        userId: 'user-123',
        channelId: 'channel-1',
        egressId: 'egress-123',
        status: 'stopped',
        error: null,
        segmentPath: 'session-1',
        startedAt: new Date(Date.now() - 10 * 60 * 1000),
        endedAt: new Date(Date.now() - 60 * 1000),
      };

      databaseService.egressSession.findFirst
        .mockResolvedValueOnce(null)
        .mockResolvedValueOnce(staleSession);
      mockEgressClient.listEgress.mockResolvedValue([]); // Egress gone

      const result = await service.getSessionInfo('user-123');

      expect(result.hasActiveSession).toBe(false);
      expect(websocketService.sendToRoom).toHaveBeenCalledTimes(1);
      expect(websocketService.sendToRoom).toHaveBeenCalledWith(
        'user:user-123',
        ServerEvents.REPLAY_BUFFER_STOPPED,
        expect.objectContaining({
          sessionId: 'session-1',
          egressId: 'egress-123',
          channelId: 'channel-1',
        }),
      );
    });

    it('sends nothing for the first session-info after a normal stop (#670)', async () => {
      const activeSession = {
        id: 'session-1',
        userId: 'user-123',
        channelId: 'channel-1',
        egressId: 'egress-123',
        status: 'active',
        segmentPath: 'session-1',
        startedAt: new Date(Date.now() - 10 * 60 * 1000),
      };
      databaseService.egressSession.findFirst.mockResolvedValueOnce(
        activeSession,
      );
      mockEgressClient.stopEgress.mockResolvedValue(undefined);
      storageService.deleteSegmentDirectory.mockResolvedValue(undefined);

      await service.stopReplayBuffer('user-123');
      const written = databaseService.egressSession.update.mock.calls[0][0] as {
        data: { status: string };
      };
      expect(written.data.status).toBe('stopped_by_user');

      // Now the frontend's first status poll: no active session, and the
      // row the stop path wrote as its most recent one.
      databaseService.egressSession.findFirst.mockReset();
      databaseService.egressSession.findFirst
        .mockResolvedValueOnce(null)
        .mockResolvedValueOnce({
          ...activeSession,
          status: written.data.status,
          endedAt: new Date(),
        });

      const result = await service.getSessionInfo('user-123');

      expect(result.hasActiveSession).toBe(false);
      expect(mockEgressClient.listEgress).not.toHaveBeenCalled();
      expect(websocketService.sendToRoom).not.toHaveBeenCalled();
    });

    it('should propagate a 503 instead of reporting inactive when LiveKit cannot be checked during the heal', async () => {
      const staleSession = {
        id: 'session-1',
        userId: 'user-123',
        channelId: 'channel-1',
        egressId: 'egress-123',
        status: 'stopped',
        error: null,
        segmentPath: 'session-1',
        startedAt: new Date(Date.now() - 10 * 60 * 1000),
        endedAt: new Date(Date.now() - 60 * 1000),
      };

      databaseService.egressSession.findFirst
        .mockResolvedValueOnce(null)
        .mockResolvedValueOnce(staleSession);
      mockEgressClient.listEgress.mockRejectedValue(
        new Error('LiveKit unreachable'),
      );

      // hasActiveSession: false would wrongly kill the Custom Trim UI for a
      // possibly-live buffer — a retryable 503 must surface instead
      await expect(service.getSessionInfo('user-123')).rejects.toBeInstanceOf(
        ServiceUnavailableException,
      );
      expect(websocketService.sendToRoom).not.toHaveBeenCalled();
      expect(databaseService.egressSession.updateMany).not.toHaveBeenCalled();
    });
  });

  // Clip library tests (getUserClips, getPublicClips, updateClip, deleteClip, shareClip)
  // have been moved to clip-library.service.spec.ts

  describe('getRemuxedSegmentPath', () => {
    it('should delegate to ReplaySegmentsService', async () => {
      replaySegmentsService.getRemuxedSegmentPath.mockResolvedValue(
        '/tmp/hls-remux-cache/user-123/segment_00001.ts',
      );

      const result = await service.getRemuxedSegmentPath(
        'user-123',
        'segment_00001.ts',
      );

      expect(replaySegmentsService.getRemuxedSegmentPath).toHaveBeenCalledWith(
        'user-123',
        'segment_00001.ts',
      );
      expect(result).toBe('/tmp/hls-remux-cache/user-123/segment_00001.ts');
    });
  });

  // Segment lifecycle tests (cleanupOldSegments, cleanupOrphanedSessions,
  // cleanupRemuxCache, listCompleteSegments, getSegmentPath, getRemuxedSegmentPath)
  // have been moved to replay-segments.service.spec.ts

  describe('captureReplay', () => {
    const userId = 'user-123';
    const dto = {
      durationMinutes: 1 as const,
      destination: 'library' as const,
    };

    beforeEach(() => {
      databaseService.egressSession.findFirst.mockResolvedValue({
        id: 'session-1',
        userId,
        channelId: 'channel-1',
        status: 'active',
        segmentPath: 'session-1',
      });
      // Segment listing/filtering is delegated to ReplaySegmentsService
      replaySegmentsService.listCompleteSegments.mockResolvedValue([
        {
          filename: '2025-01-01T000000-segment_00000.ts',
          sequence: 0,
          path: '/app/storage/replay-segments/session-1/2025-01-01T000000-segment_00000.ts',
        },
        {
          filename: '2025-01-01T000010-segment_00001.ts',
          sequence: 1,
          path: '/app/storage/replay-segments/session-1/2025-01-01T000010-segment_00001.ts',
        },
      ]);
      storageService.ensureDirectory.mockResolvedValue(undefined);
      ffmpegService.concatenateSegments.mockResolvedValue(undefined);
      ffmpegService.getVideoDuration.mockResolvedValue(20);
      storageService.getFileStats.mockResolvedValue({ size: 1024000 });
      storageService.createReadStream.mockReturnValue({
        on: jest.fn().mockImplementation(function (
          this: any,
          event: string,
          cb: (arg?: any) => void,
        ) {
          if (event === 'end') cb();
          return this;
        }),
      });
      databaseService.file.create.mockResolvedValue({
        id: 'file-1',
        filename: 'replay-123.mp4',
      });
      databaseService.replayClip.create.mockResolvedValue({
        id: 'clip-1',
      });
      thumbnailService.generateVideoThumbnail.mockResolvedValue(
        '/app/uploads/thumbnails/file-1.jpg',
      );
      databaseService.file.update.mockResolvedValue({});
    });

    it('stores the probed clip dimensions on the file record', async () => {
      mediaDimensionsService.read.mockResolvedValue({
        width: 1920,
        height: 1080,
      });

      await service.captureReplay(userId, dto);

      expect(mediaDimensionsService.read).toHaveBeenCalledWith(
        expect.stringContaining('replay-'),
        'video/mp4',
      );
      expect(databaseService.file.create).toHaveBeenCalledWith({
        data: expect.objectContaining({ width: 1920, height: 1080 }),
      });
    });

    it('still creates the clip when the dimension probe returns null', async () => {
      mediaDimensionsService.read.mockResolvedValue(null);

      const result = await service.captureReplay(userId, dto);

      expect(result.clipId).toBe('clip-1');
      expect(databaseService.file.create).toHaveBeenCalledWith({
        data: expect.objectContaining({ width: null, height: null }),
      });
    });

    it('should call generateVideoThumbnail after file creation', async () => {
      await service.captureReplay(userId, dto);

      expect(thumbnailService.generateVideoThumbnail).toHaveBeenCalledWith(
        expect.stringContaining('replay-'),
        'file-1',
      );
    });

    it('should update file record with thumbnailPath on success', async () => {
      await service.captureReplay(userId, dto);

      expect(databaseService.file.update).toHaveBeenCalledWith({
        where: { id: 'file-1' },
        data: { thumbnailPath: '/app/uploads/thumbnails/file-1.jpg' },
      });
    });

    it('should not fail captureReplay when thumbnail generation fails', async () => {
      thumbnailService.generateVideoThumbnail.mockRejectedValue(
        new Error('FFmpeg not found'),
      );

      // captureReplay should still succeed (error is logged, not thrown)
      const result = await service.captureReplay(userId, dto);

      expect(result.clipId).toBe('clip-1');
      expect(result.fileId).toBe('file-1');
    });

    it('should finish thumbnail generation before emitting the clip message event', async () => {
      const channelDto = {
        durationMinutes: 1 as const,
        destination: 'channel' as const,
        targetChannelId: 'target-channel-1',
      };
      databaseService.channel.findUnique.mockResolvedValue({
        id: 'target-channel-1',
        communityId: 'community-1',
      });
      databaseService.membership.findFirst.mockResolvedValue({
        id: 'membership-1',
        userId,
        communityId: 'community-1',
      });
      eventEmitter.emitAsync.mockResolvedValue([{ messageId: 'message-1' }]);

      const callOrder: string[] = [];
      databaseService.file.update.mockImplementation(() => {
        callOrder.push('thumbnail-saved');
        return Promise.resolve({});
      });
      eventEmitter.emitAsync.mockImplementation(() => {
        callOrder.push('message-emitted');
        return Promise.resolve([{ messageId: 'message-1' }]);
      });

      await service.captureReplay(userId, channelDto);

      // The broadcast message must carry hasThumbnail: true, so the
      // thumbnail has to be persisted before the message is created
      expect(callOrder).toEqual(['thumbnail-saved', 'message-emitted']);
    });

    it('should pass only complete segments (from ReplaySegmentsService) to FFmpeg', async () => {
      // ReplaySegmentsService already filtered out the incomplete segment_00000
      replaySegmentsService.listCompleteSegments.mockResolvedValue([
        {
          filename: '2025-01-01T000010-segment_00001.ts',
          sequence: 1,
          path: '/app/storage/replay-segments/session-1/2025-01-01T000010-segment_00001.ts',
        },
        {
          filename: '2025-01-01T000020-segment_00002.ts',
          sequence: 2,
          path: '/app/storage/replay-segments/session-1/2025-01-01T000020-segment_00002.ts',
        },
      ]);

      await service.captureReplay(userId, dto);

      // FFmpeg should only receive the 2 complete segments
      expect(ffmpegService.concatenateSegments).toHaveBeenCalledWith(
        expect.arrayContaining([
          expect.stringContaining('segment_00001.ts'),
          expect.stringContaining('segment_00002.ts'),
        ]),
        expect.any(String),
        undefined,
      );
      const segmentPaths = ffmpegService.concatenateSegments.mock.calls[0][0];
      expect(segmentPaths).toHaveLength(2);
      expect(segmentPaths[0]).not.toContain('segment_00000.ts');
    });

    it('should clamp custom range when end exceeds available buffer', async () => {
      // 5 segments available (50 seconds)
      replaySegmentsService.listCompleteSegments.mockResolvedValue(
        [0, 1, 2, 3, 4].map((sequence) => ({
          filename: `2025-01-01T0000${sequence}0-segment_0000${sequence}.ts`,
          sequence,
          path: `/app/storage/replay-segments/session-1/2025-01-01T0000${sequence}0-segment_0000${sequence}.ts`,
        })),
      );

      const customDto = {
        startSeconds: 10,
        endSeconds: 130, // Exceeds 50s buffer
        destination: 'library' as const,
      };

      const result = await service.captureReplay(userId, customDto);

      // Should succeed (clamped) instead of throwing
      expect(result.clipId).toBe('clip-1');
      // Verify FFmpeg was called (meaning it didn't throw)
      expect(ffmpegService.concatenateSegments).toHaveBeenCalled();
    });

    it('should reject a custom range that starts past the buffered recording', async () => {
      // 5 segments available (50 seconds)
      replaySegmentsService.listCompleteSegments.mockResolvedValue(
        [0, 1, 2, 3, 4].map((sequence) => ({
          filename: `2025-01-01T0000${sequence}0-segment_0000${sequence}.ts`,
          sequence,
          path: `/app/storage/replay-segments/session-1/2025-01-01T0000${sequence}0-segment_0000${sequence}.ts`,
        })),
      );

      const customDto = {
        startSeconds: 60, // Past the 50s buffer; would clamp to a negative trim
        endSeconds: 130,
        destination: 'library' as const,
      };

      await expect(service.captureReplay(userId, customDto)).rejects.toThrow(
        BadRequestException,
      );
      await expect(service.captureReplay(userId, customDto)).rejects.toThrow(
        'That part of the replay is no longer available',
      );
      expect(ffmpegService.concatenateSegments).not.toHaveBeenCalled();
      expect(databaseService.file.create).not.toHaveBeenCalled();
    });

    it('should trim from the requested start when the end passes the buffer', async () => {
      // 5 segments available (50 seconds)
      replaySegmentsService.listCompleteSegments.mockResolvedValue(
        [0, 1, 2, 3, 4].map((sequence) => ({
          filename: `2025-01-01T0000${sequence}0-segment_0000${sequence}.ts`,
          sequence,
          path: `/app/storage/replay-segments/session-1/2025-01-01T0000${sequence}0-segment_0000${sequence}.ts`,
        })),
      );

      const customDto = {
        startSeconds: 15,
        endSeconds: 130, // Clamped to the 50s buffer end
        destination: 'library' as const,
      };

      await service.captureReplay(userId, customDto);

      // 15s - 130s becomes 5s into segment 1 through 50s: 35 seconds
      expect(ffmpegService.concatenateSegments).toHaveBeenCalledWith(
        expect.any(Array),
        expect.any(String),
        { startOffset: 5, duration: 35 },
      );
    });

    it('should throw when no complete segments are available', async () => {
      // All segments are incomplete (< 10KB), so listCompleteSegments returns empty
      replaySegmentsService.listCompleteSegments.mockResolvedValue([]);

      const customDto = {
        startSeconds: 0,
        endSeconds: 10,
        destination: 'library' as const,
      };

      await expect(service.captureReplay(userId, customDto)).rejects.toThrow(
        BadRequestException,
      );
    });

    it('should throw when start time is after end time', async () => {
      const customDto = {
        startSeconds: 30,
        endSeconds: 10,
        destination: 'library' as const,
      };

      await expect(service.captureReplay(userId, customDto)).rejects.toThrow(
        'Start time must be before end time',
      );
    });

    describe('stale session recovery', () => {
      // Ended recently — within the 24h notify window
      const staleSession = {
        id: 'session-1',
        userId,
        channelId: 'channel-1',
        egressId: 'egress-123',
        status: 'stopped',
        error: null,
        segmentPath: 'session-1',
        startedAt: new Date(Date.now() - 10 * 60 * 1000),
        endedAt: new Date(Date.now() - 60 * 1000),
      };

      it('should heal the session and proceed when LiveKit says the egress is still running', async () => {
        databaseService.egressSession.findFirst
          .mockResolvedValueOnce(null) // active-session lookup misses
          .mockResolvedValueOnce(staleSession); // most-recent session lookup
        mockEgressClient.listEgress.mockResolvedValue([
          { status: EgressStatus.EGRESS_ACTIVE },
        ]);
        databaseService.egressSession.updateMany.mockResolvedValue({
          count: 1,
        });

        const result = await service.captureReplay(userId, dto);

        expect(result.clipId).toBe('clip-1');
        // Compare-and-swap on the status we read, not a blind update
        expect(databaseService.egressSession.updateMany).toHaveBeenCalledWith({
          where: { id: 'session-1', status: 'stopped' },
          data: { status: 'active', endedAt: null, error: null },
        });
        expect(websocketService.sendToRoom).not.toHaveBeenCalled();
      });

      it('should heal the session when LiveKit says the egress is starting', async () => {
        databaseService.egressSession.findFirst
          .mockResolvedValueOnce(null)
          .mockResolvedValueOnce(staleSession);
        mockEgressClient.listEgress.mockResolvedValue([
          { status: EgressStatus.EGRESS_STARTING },
        ]);
        databaseService.egressSession.updateMany.mockResolvedValue({
          count: 1,
        });

        const result = await service.captureReplay(userId, dto);

        expect(result.clipId).toBe('clip-1');
        expect(databaseService.egressSession.updateMany).toHaveBeenCalledWith({
          where: { id: 'session-1', status: 'stopped' },
          data: { status: 'active', endedAt: null, error: null },
        });
      });

      it('should NOT heal when LiveKit says the egress is ending', async () => {
        databaseService.egressSession.findFirst
          .mockResolvedValueOnce(null)
          .mockResolvedValueOnce(staleSession);
        mockEgressClient.listEgress.mockResolvedValue([
          { status: EgressStatus.EGRESS_ENDING },
        ]);

        await expect(service.captureReplay(userId, dto)).rejects.toThrow(
          'Your replay recording has ended — start screen sharing again to capture.',
        );

        // No resurrect attempt for a winding-down egress
        expect(databaseService.egressSession.updateMany).not.toHaveBeenCalled();
        expect(websocketService.sendToRoom).toHaveBeenCalledWith(
          'user:user-123',
          ServerEvents.REPLAY_BUFFER_STOPPED,
          expect.any(Object),
        );
      });

      it('should consult LiveKit before attempting any resurrect update', async () => {
        const callOrder: string[] = [];
        databaseService.egressSession.findFirst
          .mockResolvedValueOnce(null)
          .mockResolvedValueOnce(staleSession);
        mockEgressClient.listEgress.mockImplementation(() => {
          callOrder.push('listEgress');
          return Promise.resolve([{ status: EgressStatus.EGRESS_ACTIVE }]);
        });
        databaseService.egressSession.updateMany.mockImplementation(() => {
          callOrder.push('updateMany');
          return Promise.resolve({ count: 1 });
        });

        await service.captureReplay(userId, dto);

        expect(callOrder).toEqual(['listEgress', 'updateMany']);
      });

      it('should fall through to the ended path when the resurrect CAS loses the race', async () => {
        databaseService.egressSession.findFirst
          .mockResolvedValueOnce(null)
          .mockResolvedValueOnce(staleSession);
        mockEgressClient.listEgress.mockResolvedValue([
          { status: EgressStatus.EGRESS_ACTIVE },
        ]);
        // Row status changed between our read and the update (webhook or
        // another replica) — CAS matches nothing
        databaseService.egressSession.updateMany.mockResolvedValue({
          count: 0,
        });

        await expect(service.captureReplay(userId, dto)).rejects.toThrow(
          NotFoundException,
        );

        // Capture must not proceed on a lost CAS
        expect(ffmpegService.concatenateSegments).not.toHaveBeenCalled();
        expect(databaseService.replayClip.create).not.toHaveBeenCalled();
      });

      it('should emit REPLAY_BUFFER_STOPPED and throw an accurate 404 when the egress is gone', async () => {
        databaseService.egressSession.findFirst
          .mockResolvedValueOnce(null)
          .mockResolvedValueOnce(staleSession);
        mockEgressClient.listEgress.mockResolvedValue([]); // Egress gone

        await expect(service.captureReplay(userId, dto)).rejects.toThrow(
          'Your replay recording has ended — start screen sharing again to capture.',
        );

        expect(websocketService.sendToRoom).toHaveBeenCalledWith(
          'user:user-123',
          ServerEvents.REPLAY_BUFFER_STOPPED,
          expect.objectContaining({
            sessionId: 'session-1',
            egressId: 'egress-123',
            channelId: 'channel-1',
          }),
        );
        expect(databaseService.egressSession.updateMany).not.toHaveBeenCalled();
      });

      it('should skip the stop event and throw the generic 404 when the session ended more than 24h ago', async () => {
        databaseService.egressSession.findFirst
          .mockResolvedValueOnce(null)
          .mockResolvedValueOnce({
            ...staleSession,
            startedAt: new Date(Date.now() - 26 * 60 * 60 * 1000),
            endedAt: new Date(Date.now() - 25 * 60 * 60 * 1000),
          });
        mockEgressClient.listEgress.mockResolvedValue([]);

        await expect(service.captureReplay(userId, dto)).rejects.toThrow(
          'No active replay found. Start screen sharing first.',
        );

        // No phantom "Replay ended" toast for ancient sessions (stale tabs)
        expect(websocketService.sendToRoom).not.toHaveBeenCalled();
      });

      it('should emit REPLAY_BUFFER_FAILED when the stale session had failed', async () => {
        databaseService.egressSession.findFirst
          .mockResolvedValueOnce(null)
          .mockResolvedValueOnce({
            ...staleSession,
            status: 'failed',
            error: 'Codec error',
          });
        mockEgressClient.listEgress.mockResolvedValue([]);

        await expect(service.captureReplay(userId, dto)).rejects.toThrow(
          NotFoundException,
        );

        expect(websocketService.sendToRoom).toHaveBeenCalledWith(
          'user:user-123',
          ServerEvents.REPLAY_BUFFER_FAILED,
          expect.objectContaining({
            sessionId: 'session-1',
            error: 'Codec error',
          }),
        );
      });

      it('should throw a retryable 503 when listEgress itself fails, without emitting or touching the row', async () => {
        databaseService.egressSession.findFirst
          .mockResolvedValueOnce(null)
          .mockResolvedValueOnce(staleSession);
        mockEgressClient.listEgress.mockRejectedValue(
          new Error('LiveKit unreachable'),
        );

        const promise = service.captureReplay(userId, dto);
        await expect(promise).rejects.toBeInstanceOf(
          ServiceUnavailableException,
        );
        await expect(promise).rejects.toThrow(
          'Could not check your replay status — please try again.',
        );

        // LiveKit unreachable means the recording may still be alive —
        // no "ended" event, no DB state change
        expect(websocketService.sendToRoom).not.toHaveBeenCalled();
        expect(databaseService.egressSession.update).not.toHaveBeenCalled();
        expect(databaseService.egressSession.updateMany).not.toHaveBeenCalled();
      });

      it('should throw the generic 404 when the user has no sessions at all', async () => {
        databaseService.egressSession.findFirst
          .mockResolvedValueOnce(null)
          .mockResolvedValueOnce(null);

        await expect(service.captureReplay(userId, dto)).rejects.toThrow(
          'No active replay found. Start screen sharing first.',
        );

        expect(websocketService.sendToRoom).not.toHaveBeenCalled();
        expect(mockEgressClient.listEgress).not.toHaveBeenCalled();
      });
    });

    describe('destination authorization', () => {
      it('should throw ForbiddenException when the user may not post files in the channel (non-member, private, read-only, timed out)', async () => {
        const channelDto = {
          durationMinutes: 1 as const,
          destination: 'channel' as const,
          targetChannelId: 'target-channel-1',
        };

        // Channel exists and belongs to a community
        databaseService.channel.findUnique.mockResolvedValue({
          id: 'target-channel-1',
          communityId: 'community-1',
        });
        // May capture in the session's channel, not post in the target
        permissionsService.userHasChannelActions.mockImplementation(
          (_user: string, channelId: string) =>
            Promise.resolve(channelId !== 'target-channel-1'),
        );

        await expect(service.captureReplay(userId, channelDto)).rejects.toThrow(
          ForbiddenException,
        );
        expect(permissionsService.userHasChannelActions).toHaveBeenCalledWith(
          userId,
          'target-channel-1',
          [RbacActions.CREATE_MESSAGE, RbacActions.ATTACH_FILES],
        );
      });

      it('should leave no file, clip or quota charge when the destination refuses the capture', async () => {
        const channelDto = {
          durationMinutes: 1 as const,
          destination: 'channel' as const,
          targetChannelId: 'target-channel-1',
        };

        databaseService.channel.findUnique.mockResolvedValue({
          id: 'target-channel-1',
          communityId: 'community-1',
        });
        // May capture in the session's channel, not post in the target
        permissionsService.userHasChannelActions.mockImplementation(
          (_user: string, channelId: string) =>
            Promise.resolve(channelId !== 'target-channel-1'),
        );

        await expect(service.captureReplay(userId, channelDto)).rejects.toThrow(
          ForbiddenException,
        );

        // The destination is checked before encoding, so nothing was made
        expect(ffmpegService.concatenateSegments).not.toHaveBeenCalled();
        expect(databaseService.file.create).not.toHaveBeenCalled();
        expect(databaseService.replayClip.create).not.toHaveBeenCalled();
        expect(storageQuotaService.incrementUserStorage).not.toHaveBeenCalled();
      });

      it('should throw NotFoundException when posting to nonexistent channel', async () => {
        const channelDto = {
          durationMinutes: 1 as const,
          destination: 'channel' as const,
          targetChannelId: 'nonexistent-channel',
        };

        databaseService.channel.findUnique.mockResolvedValue(null);

        await expect(service.captureReplay(userId, channelDto)).rejects.toThrow(
          NotFoundException,
        );
      });

      it('should throw ForbiddenException when posting to DM without group membership', async () => {
        const dmDto = {
          durationMinutes: 1 as const,
          destination: 'dm' as const,
          targetDirectMessageGroupId: 'dm-group-1',
        };

        // User is NOT a member of the DM group
        databaseService.directMessageGroupMember.findFirst.mockResolvedValue(
          null,
        );

        await expect(service.captureReplay(userId, dmDto)).rejects.toThrow(
          ForbiddenException,
        );
      });

      it('should succeed when user may post files in the channel', async () => {
        const channelDto = {
          durationMinutes: 1 as const,
          destination: 'channel' as const,
          targetChannelId: 'target-channel-1',
        };

        // Channel exists
        databaseService.channel.findUnique.mockResolvedValue({
          id: 'target-channel-1',
          communityId: 'community-1',
        });
        // User IS a member
        databaseService.membership.findFirst.mockResolvedValue({
          id: 'membership-1',
          userId,
          communityId: 'community-1',
        });
        // Mock the clip-message domain event handled by the messages module
        eventEmitter.emitAsync.mockResolvedValue([{ messageId: 'message-1' }]);

        const result = await service.captureReplay(userId, channelDto);

        expect(result.clipId).toBe('clip-1');
        expect(result.messageId).toBe('message-1');
        expect(eventEmitter.emitAsync).toHaveBeenCalledWith(
          CLIP_MESSAGE_CREATE,
          expect.objectContaining({
            authorId: userId,
            destination: 'channel',
            targetChannelId: 'target-channel-1',
          }),
        );
      });

      it('should succeed when user is a DM group member', async () => {
        const dmDto = {
          durationMinutes: 1 as const,
          destination: 'dm' as const,
          targetDirectMessageGroupId: 'dm-group-1',
        };

        // User IS a member of the DM group
        databaseService.directMessageGroupMember.findFirst.mockResolvedValue({
          id: 'dm-member-1',
          groupId: 'dm-group-1',
          userId,
        });
        // Mock the clip-message domain event handled by the messages module
        eventEmitter.emitAsync.mockResolvedValue([{ messageId: 'message-2' }]);

        const result = await service.captureReplay(userId, dmDto);

        expect(result.clipId).toBe('clip-1');
        expect(result.messageId).toBe('message-2');
        expect(eventEmitter.emitAsync).toHaveBeenCalledWith(
          CLIP_MESSAGE_CREATE,
          expect.objectContaining({
            authorId: userId,
            destination: 'dm',
            targetDirectMessageGroupId: 'dm-group-1',
          }),
        );
      });
    });
  });

  describe('reconcileEgressStatus', () => {
    const missingSession = {
      id: 'session-1',
      egressId: 'missing-egress',
      userId: 'user-123',
      channelId: 'channel-1',
      status: 'active',
    };

    it('should not act on the first listEgress miss (two-strikes rule)', async () => {
      databaseService.egressSession.findMany.mockResolvedValue([
        missingSession,
      ]);
      mockEgressClient.listEgress.mockResolvedValue([]); // Egress not found

      await service.reconcileEgressStatus();

      // A single empty response can be a transient blip — flipping the row
      // and emitting here would kill the capture button for a live share
      expect(databaseService.egressSession.update).not.toHaveBeenCalled();
      expect(websocketService.sendToRoom).not.toHaveBeenCalled();
    });

    it('should mark stopped and emit REPLAY_BUFFER_STOPPED on the second consecutive miss', async () => {
      databaseService.egressSession.findMany.mockResolvedValue([
        missingSession,
      ]);
      mockEgressClient.listEgress.mockResolvedValue([]); // Egress not found

      await service.reconcileEgressStatus(); // first miss — strike only
      await service.reconcileEgressStatus(); // second miss — act

      expect(databaseService.egressSession.update).toHaveBeenCalledTimes(1);
      expect(databaseService.egressSession.update).toHaveBeenCalledWith(
        expect.objectContaining({
          where: { id: 'session-1' },
          data: expect.objectContaining({
            status: 'stopped',
          }),
        }),
      );
      // Without this event the frontend keeps showing the capture button
      // and every capture attempt 404s (issue #302)
      expect(websocketService.sendToRoom).toHaveBeenCalledWith(
        'user:user-123',
        ServerEvents.REPLAY_BUFFER_STOPPED,
        expect.objectContaining({
          sessionId: 'session-1',
          egressId: 'missing-egress',
          channelId: 'channel-1',
        }),
      );
    });

    it('should clear the strike when the egress reappears between passes', async () => {
      databaseService.egressSession.findMany.mockResolvedValue([
        missingSession,
      ]);
      mockEgressClient.listEgress
        .mockResolvedValueOnce([]) // miss #1 — strike
        .mockResolvedValueOnce([{ status: EgressStatus.EGRESS_ACTIVE }]) // found again — strike cleared
        .mockResolvedValueOnce([]); // isolated miss — strike #1 again, no action

      await service.reconcileEgressStatus();
      await service.reconcileEgressStatus();
      await service.reconcileEgressStatus();

      expect(databaseService.egressSession.update).not.toHaveBeenCalled();
      expect(websocketService.sendToRoom).not.toHaveBeenCalled();

      // A fourth pass with a second consecutive miss finally acts
      mockEgressClient.listEgress.mockResolvedValueOnce([]);
      await service.reconcileEgressStatus();

      expect(databaseService.egressSession.update).toHaveBeenCalledTimes(1);
    });

    it('should update session when LiveKit shows failed status', async () => {
      const activeSession = {
        id: 'session-1',
        egressId: 'failed-egress',
        status: 'active',
      };

      databaseService.egressSession.findMany.mockResolvedValue([activeSession]);
      mockEgressClient.listEgress.mockResolvedValue([
        { status: EgressStatus.EGRESS_FAILED },
      ]);

      await service.reconcileEgressStatus();

      expect(databaseService.egressSession.update).toHaveBeenCalledWith(
        expect.objectContaining({
          where: { id: 'session-1' },
          data: expect.objectContaining({
            status: 'failed',
          }),
        }),
      );
    });

    it('should not update when status matches', async () => {
      const activeSession = {
        id: 'session-1',
        egressId: 'active-egress',
        status: 'active',
      };

      databaseService.egressSession.findMany.mockResolvedValue([activeSession]);
      mockEgressClient.listEgress.mockResolvedValue([
        { status: EgressStatus.EGRESS_ACTIVE },
      ]);

      await service.reconcileEgressStatus();

      expect(databaseService.egressSession.update).not.toHaveBeenCalled();
    });

    it('should skip a pass while a previous one is still in flight, then run again after it settles', async () => {
      databaseService.egressSession.findMany.mockResolvedValue([
        {
          id: 'session-1',
          egressId: 'active-egress',
          userId: 'user-123',
          channelId: 'channel-1',
          status: 'active',
        },
      ]);

      // Deferred listEgress keeps the first pass hanging mid-reconcile
      // (the bootstrap fire-and-forget vs cron overlap scenario)
      let resolveListEgress!: (value: unknown[]) => void;
      mockEgressClient.listEgress.mockReturnValueOnce(
        new Promise((resolve) => {
          resolveListEgress = resolve;
        }),
      );

      const firstPass = service.reconcileEgressStatus();
      // Let the first pass advance to the in-flight listEgress await
      await new Promise((resolve) => setImmediate(resolve));
      expect(mockEgressClient.listEgress).toHaveBeenCalledTimes(1);

      // Second concurrent invocation must bail out immediately
      await service.reconcileEgressStatus();
      expect(databaseService.egressSession.findMany).toHaveBeenCalledTimes(1);
      expect(mockEgressClient.listEgress).toHaveBeenCalledTimes(1);

      resolveListEgress([{ status: EgressStatus.EGRESS_ACTIVE }]);
      await firstPass;

      // Guard released — a later pass reconciles again
      mockEgressClient.listEgress.mockResolvedValue([
        { status: EgressStatus.EGRESS_ACTIVE },
      ]);
      await service.reconcileEgressStatus();
      expect(databaseService.egressSession.findMany).toHaveBeenCalledTimes(2);
    });
  });

  describe('streamReplay', () => {
    const userId = 'user-123';
    const activeSession = {
      id: 'session-1',
      userId,
      channelId: 'channel-1',
      egressId: 'egress-123',
      status: 'active',
      error: null,
      segmentPath: 'session-1',
      startedAt: new Date('2025-01-01'),
    };

    beforeEach(() => {
      replaySegmentsService.listCompleteSegments.mockResolvedValue([
        {
          filename: '2025-01-01T000000-segment_00000.ts',
          sequence: 0,
          path: '/app/storage/replay-segments/session-1/2025-01-01T000000-segment_00000.ts',
        },
      ]);
      ffmpegService.concatenateSegments.mockResolvedValue(undefined);
    });

    it('should stream from an active session', async () => {
      databaseService.egressSession.findFirst.mockResolvedValue(activeSession);

      const result = await service.streamReplay(userId, { durationMinutes: 1 });

      expect(result).toContain('replay-stream-user-123');
      expect(ffmpegService.concatenateSegments).toHaveBeenCalled();
    });

    it('cuts a custom range for the download, as a capture would', async () => {
      databaseService.egressSession.findFirst.mockResolvedValue(activeSession);
      replaySegmentsService.listCompleteSegments.mockResolvedValue(
        Array.from({ length: 12 }, (_, sequence) => ({
          filename: `segment_${sequence}.ts`,
          sequence,
          path: `/app/storage/replay-segments/session-1/segment_${sequence}.ts`,
        })),
      );

      await service.streamReplay(userId, {
        startSeconds: 15,
        endSeconds: 25,
      });

      // Segments 1-2 cover [10, 30); the trim skips 5 s and keeps 10.
      expect(ffmpegService.concatenateSegments).toHaveBeenCalledWith(
        [
          '/app/storage/replay-segments/session-1/segment_1.ts',
          '/app/storage/replay-segments/session-1/segment_2.ts',
        ],
        expect.stringContaining('replay-stream-user-123'),
        { startOffset: 5, duration: 10 },
      );
    });

    it('should delete the temp file and rethrow when FFmpeg fails', async () => {
      databaseService.egressSession.findFirst.mockResolvedValue(activeSession);
      storageService.deleteFile.mockResolvedValue(undefined);
      ffmpegService.concatenateSegments.mockRejectedValue(
        new Error('ffmpeg exited 1'),
      );

      await expect(
        service.streamReplay(userId, { durationMinutes: 1 }),
      ).rejects.toThrow('ffmpeg exited 1');

      expect(storageService.deleteFile).toHaveBeenCalledWith(
        expect.stringContaining('replay-stream-user-123'),
      );
    });

    it('should heal the session and stream when LiveKit says the egress is still running', async () => {
      databaseService.egressSession.findFirst
        .mockResolvedValueOnce(null) // active-session lookup misses
        .mockResolvedValueOnce({ ...activeSession, status: 'stopped' });
      mockEgressClient.listEgress.mockResolvedValue([
        { status: EgressStatus.EGRESS_ACTIVE },
      ]);
      databaseService.egressSession.updateMany.mockResolvedValue({ count: 1 });

      const result = await service.streamReplay(userId, { durationMinutes: 1 });

      expect(result).toContain('replay-stream-user-123');
      expect(databaseService.egressSession.updateMany).toHaveBeenCalledWith({
        where: { id: 'session-1', status: 'stopped' },
        data: { status: 'active', endedAt: null, error: null },
      });
    });

    it('should emit REPLAY_BUFFER_STOPPED and throw an accurate 404 when the egress is gone', async () => {
      databaseService.egressSession.findFirst
        .mockResolvedValueOnce(null)
        .mockResolvedValueOnce({
          ...activeSession,
          status: 'stopped',
          endedAt: new Date(Date.now() - 60 * 1000),
        });
      mockEgressClient.listEgress.mockResolvedValue([]);

      await expect(
        service.streamReplay(userId, { durationMinutes: 1 }),
      ).rejects.toThrow(
        'Your replay recording has ended — start screen sharing again to capture.',
      );

      expect(websocketService.sendToRoom).toHaveBeenCalledWith(
        'user:user-123',
        ServerEvents.REPLAY_BUFFER_STOPPED,
        expect.objectContaining({
          sessionId: 'session-1',
          egressId: 'egress-123',
          channelId: 'channel-1',
        }),
      );
    });
  });

  describe('onApplicationBootstrap', () => {
    it('should run egress reconciliation once at startup', () => {
      const reconcileSpy = jest
        .spyOn(service, 'reconcileEgressStatus')
        .mockResolvedValue(undefined);

      service.onApplicationBootstrap();

      expect(reconcileSpy).toHaveBeenCalledTimes(1);
    });

    it('should not await reconciliation, so a hung LiveKit cannot block boot', () => {
      // Never-resolving promise — if bootstrap awaited it, this test would
      // time out (and in production app.listen() would never be reached,
      // failing k8s startup probes)
      const reconcileSpy = jest
        .spyOn(service, 'reconcileEgressStatus')
        .mockReturnValue(new Promise(() => {}));

      const result = service.onApplicationBootstrap();

      expect(result).toBeUndefined();
      expect(reconcileSpy).toHaveBeenCalledTimes(1);
    });

    it('should not throw or leave an unhandled rejection when startup reconciliation fails', async () => {
      jest
        .spyOn(service, 'reconcileEgressStatus')
        .mockRejectedValue(new Error('LiveKit down'));

      expect(() => service.onApplicationBootstrap()).not.toThrow();

      // Flush the microtask queue so the .catch handler runs (an unhandled
      // rejection here would fail the test run)
      await new Promise((resolve) => setImmediate(resolve));
    });
  });
});

describe('isEgressAlreadyEndedError', () => {
  it.each([
    ['not_found', egressDoesNotExist()],
    ['a plain "egress does not exist"', new Error('egress does not exist')],
    ['EGRESS_ENDING', cannotBeStopped('EGRESS_ENDING')],
    ['EGRESS_COMPLETE', cannotBeStopped('EGRESS_COMPLETE')],
    ['EGRESS_FAILED', cannotBeStopped('EGRESS_FAILED')],
    ['EGRESS_ABORTED', cannotBeStopped('EGRESS_ABORTED')],
    ['EGRESS_LIMIT_REACHED', cannotBeStopped('EGRESS_LIMIT_REACHED')],
  ])('is true for %s', (_label, error) => {
    expect(isEgressAlreadyEndedError(error)).toBe(true);
  });

  it.each([
    ['a STARTING status', cannotBeStopped('EGRESS_STARTING')],
    ['an ACTIVE status', cannotBeStopped('EGRESS_ACTIVE')],
    ['a timeout', requestTimedOut()],
    [
      'another failed_precondition',
      new TwirpError(
        'Precondition Failed',
        'egress not connected',
        412,
        'failed_precondition',
      ),
    ],
    ['a network error', new Error('Network timeout')],
    ['a non-error value', 'boom'],
  ])('is false for %s', (_label, error) => {
    expect(isEgressAlreadyEndedError(error)).toBe(false);
  });
});
