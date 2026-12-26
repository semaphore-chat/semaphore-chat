import { Prisma } from '@prisma/client';
import { TestBed } from '@suites/unit';
import type { Mocked } from '@suites/doubles.jest';
import { EventEmitter2 } from '@nestjs/event-emitter';
import { ClipLibraryService } from './clip-library.service';
import { DatabaseService } from '@/database/database.service';
import { StorageService } from '@/storage/storage.service';
import { ForbiddenException, NotFoundException } from '@nestjs/common';
import { RbacActions } from '@prisma/client';
import { PermissionsService } from '@/roles/permissions.service';
import {
  CLIP_MESSAGE_CREATE,
  ClipMessageCreateEvent,
} from '@/common/events/clip-message.events';
import { ClipMessageListener } from '@/messages/clip-message.listener';
import { MessagePostService } from '@/messages/posting/message-post.service';

describe('ClipLibraryService', () => {
  let service: ClipLibraryService;

  const mockDatabaseService = {
    replayClip: {
      findMany: jest.fn(),
      findFirst: jest.fn(),
      update: jest.fn(),
      deleteMany: jest.fn(),
    },
    file: {
      deleteMany: jest.fn(),
      updateMany: jest.fn(),
    },
    $transaction: jest.fn(),
    $queryRaw: jest.fn(),
    $executeRaw: jest.fn(),
    channel: {
      findUnique: jest.fn(),
    },
    membership: {
      findFirst: jest.fn(),
    },
    directMessageGroupMember: {
      findFirst: jest.fn(),
    },
    channelMembership: {
      findFirst: jest.fn(),
    },
  };

  let storageService: Mocked<StorageService>;
  let eventEmitter: Mocked<EventEmitter2>;
  let permissionsService: Mocked<PermissionsService>;

  beforeEach(async () => {
    const { unit, unitRef } = await TestBed.solitary(ClipLibraryService)
      .mock(DatabaseService)
      .final(mockDatabaseService)
      .compile();

    service = unit;
    storageService = unitRef.get(StorageService);
    eventEmitter = unitRef.get(EventEmitter2);
    permissionsService = unitRef.get(PermissionsService);

    // Reset all mocks before each test
    jest.clearAllMocks();
    mockDatabaseService.$transaction.mockImplementation(
      (run: (tx: typeof mockDatabaseService) => unknown) =>
        run(mockDatabaseService),
    );
  });

  describe('getUserClips', () => {
    it('should return user clips with formatted data', async () => {
      const clips = [
        {
          id: 'clip-1',
          fileId: 'file-1',
          channelId: 'channel-1',
          durationSeconds: 60,
          isPublic: false,
          capturedAt: new Date('2025-01-01'),
          file: {
            id: 'file-1',
            filename: 'clip.mp4',
            size: 1000000,
          },
        },
      ];

      mockDatabaseService.replayClip.findMany.mockResolvedValue(clips);

      const result = await service.getUserClips('user-123');

      expect(result).toHaveLength(1);
      expect(result[0].id).toBe('clip-1');
      expect(result[0].fileId).toBe('file-1');
      expect(result[0].channelId).toBe('channel-1');
      expect(result[0].durationSeconds).toBe(60);
      expect(result[0].isPublic).toBe(false);
      expect(result[0].downloadUrl).toBe('/file/file-1');
      expect(result[0].sizeBytes).toBe(1000000);
      expect(result[0].filename).toBe('clip.mp4');
    });

    it('should return empty array when user has no clips', async () => {
      mockDatabaseService.replayClip.findMany.mockResolvedValue([]);

      const result = await service.getUserClips('user-123');

      expect(result).toEqual([]);
    });
  });

  describe('getPublicClips', () => {
    it('carries no channel id', async () => {
      mockDatabaseService.replayClip.findMany.mockResolvedValue([
        {
          id: 'clip-1',
          fileId: 'file-1',
          channelId: 'channel-1',
          durationSeconds: 60,
          isPublic: true,
          capturedAt: new Date('2025-01-01'),
          file: { id: 'file-1', filename: 'clip.mp4', size: 1 },
        },
      ]);

      const [clip] = await service.getPublicClips('user-123');

      expect(clip.channelId).toBeNull();
    });

    it('should return only public clips for a user', async () => {
      const clips = [
        {
          id: 'clip-1',
          fileId: 'file-1',
          channelId: 'channel-1',
          durationSeconds: 60,
          isPublic: true,
          capturedAt: new Date('2025-01-01'),
          file: {
            id: 'file-1',
            filename: 'clip.mp4',
            size: 1000000,
          },
        },
      ];

      mockDatabaseService.replayClip.findMany.mockResolvedValue(clips);

      const result = await service.getPublicClips('user-123');

      expect(result).toHaveLength(1);
      expect(result[0].isPublic).toBe(true);
      expect(mockDatabaseService.replayClip.findMany).toHaveBeenCalledWith(
        expect.objectContaining({
          where: {
            userId: 'user-123',
            isPublic: true,
          },
        }),
      );
    });
  });

  describe('updateClip', () => {
    it('should update clip isPublic status', async () => {
      const clip = {
        id: 'clip-1',
        userId: 'user-123',
        fileId: 'file-1',
        channelId: 'channel-1',
        durationSeconds: 60,
        isPublic: false,
        capturedAt: new Date('2025-01-01'),
        file: {
          id: 'file-1',
          filename: 'clip.mp4',
          size: 1000000,
        },
      };

      const updatedClip = {
        ...clip,
        isPublic: true,
      };

      mockDatabaseService.replayClip.findFirst.mockResolvedValue(clip);
      mockDatabaseService.replayClip.update.mockResolvedValue(updatedClip);

      const result = await service.updateClip('user-123', 'clip-1', {
        isPublic: true,
      });

      expect(result.isPublic).toBe(true);
      expect(mockDatabaseService.replayClip.update).toHaveBeenCalledWith(
        expect.objectContaining({
          where: { id: 'clip-1' },
          data: expect.objectContaining({
            isPublic: true,
          }),
        }),
      );
    });

    it('answers 404 when the clip is deleted while it is renamed', async () => {
      mockDatabaseService.replayClip.findFirst.mockResolvedValue({
        id: 'clip-1',
        fileId: 'file-1',
      });
      mockDatabaseService.replayClip.update.mockRejectedValue(
        new Prisma.PrismaClientKnownRequestError('gone', {
          code: 'P2025',
          clientVersion: 'x',
        }),
      );

      await expect(
        service.updateClip('user-123', 'clip-1', { name: 'late' }),
      ).rejects.toThrow(NotFoundException);
    });

    it('renames the clip, and its file only while no message has it', async () => {
      const clip = {
        id: 'clip-1',
        fileId: 'file-1',
        name: null,
        file: {
          id: 'file-1',
          filename: 'replay-1.mp4',
          size: 1,
          thumbnailPath: '/t.jpg',
        },
      };
      mockDatabaseService.replayClip.findFirst.mockResolvedValue(clip);
      mockDatabaseService.replayClip.update.mockResolvedValue({
        ...clip,
        name: 'Boss: down',
        file: { ...clip.file, filename: 'Boss. down.mp4' },
      });

      const result = await service.updateClip('user-123', 'clip-1', {
        name: 'Boss: down',
      });

      expect(mockDatabaseService.file.updateMany).toHaveBeenCalledWith({
        where: { id: 'file-1', messageAttachments: { none: {} } },
        data: { filename: 'Boss. down.mp4' },
      });
      expect(mockDatabaseService.replayClip.update).toHaveBeenCalledWith(
        expect.objectContaining({ data: { name: 'Boss: down' } }),
      );
      expect(result).toMatchObject({
        name: 'Boss: down',
        filename: 'Boss. down.mp4',
        hasThumbnail: true,
      });
    });

    it('should throw NotFoundException when clip not found', async () => {
      mockDatabaseService.replayClip.findFirst.mockResolvedValue(null);

      await expect(
        service.updateClip('user-123', 'nonexistent', { isPublic: true }),
      ).rejects.toThrow(NotFoundException);
    });
  });

  describe('deleteClip', () => {
    const provider = { deleteFile: jest.fn() };
    beforeEach(() => {
      provider.deleteFile.mockReset().mockResolvedValue(undefined);
      storageService.getProvider.mockReturnValue(provider as never);
    });

    it('should delete clip and associated file', async () => {
      const clip = {
        id: 'clip-1',
        userId: 'user-123',
        fileId: 'file-1',
        file: {
          id: 'file-1',
          storagePath: '/uploads/replays/user-123/clip.mp4',
          storageType: 'S3',
          thumbnailPath: '/uploads/thumbnails/file-1.jpg',
        },
      };

      mockDatabaseService.replayClip.findFirst.mockResolvedValue(clip);
      mockDatabaseService.replayClip.deleteMany.mockResolvedValue({ count: 1 });
      await service.deleteClip('user-123', 'clip-1');

      expect(mockDatabaseService.replayClip.deleteMany).toHaveBeenCalledWith({
        where: { id: 'clip-1', userId: 'user-123' },
      });
      expect(mockDatabaseService.file.deleteMany).toHaveBeenCalledWith({
        where: { id: 'file-1', deletedAt: { not: null } },
      });
      expect(storageService.getProvider).toHaveBeenCalledWith('S3');
      expect(provider.deleteFile).toHaveBeenCalledWith(
        '/uploads/replays/user-123/clip.mp4',
      );
      expect(provider.deleteFile).toHaveBeenCalledWith(
        '/uploads/thumbnails/file-1.jpg',
      );
    });

    it('should throw NotFoundException when clip not found', async () => {
      mockDatabaseService.replayClip.findFirst.mockResolvedValue(null);

      await expect(
        service.deleteClip('user-123', 'nonexistent'),
      ).rejects.toThrow(NotFoundException);
    });

    it('should handle file deletion failure gracefully', async () => {
      const clip = {
        id: 'clip-1',
        userId: 'user-123',
        fileId: 'file-1',
        file: {
          id: 'file-1',
          storagePath: '/uploads/replays/user-123/clip.mp4',
        },
      };

      mockDatabaseService.replayClip.findFirst.mockResolvedValue(clip);
      mockDatabaseService.replayClip.deleteMany.mockResolvedValue({ count: 1 });
      provider.deleteFile.mockRejectedValue(new Error('File not found'));

      // Should not throw, file might already be deleted
      await expect(
        service.deleteClip('user-123', 'clip-1'),
      ).resolves.toBeUndefined();
      // The row stays for the file clean-up, which tries again
      expect(mockDatabaseService.file.deleteMany).not.toHaveBeenCalled();
    });
  });

  describe('shareClip', () => {
    it('should share clip to channel', async () => {
      const clip = {
        id: 'clip-1',
        fileId: 'file-1',
        userId: 'user-123',
        durationSeconds: 60,
        file: {
          id: 'file-1',
          size: 10485760, // 10MB
        },
      };

      mockDatabaseService.replayClip.findFirst.mockResolvedValue(clip);
      mockDatabaseService.channel.findUnique.mockResolvedValue({
        id: 'channel-1',
        communityId: 'community-1',
      });
      permissionsService.userHasChannelActions.mockResolvedValue(true);
      eventEmitter.emitAsync.mockResolvedValue([{ messageId: 'message-1' }]);

      const result = await service.shareClip('user-123', 'clip-1', {
        destination: 'channel',
        targetChannelId: 'channel-1',
      });

      expect(permissionsService.userHasChannelActions).toHaveBeenCalledWith(
        'user-123',
        'channel-1',
        [RbacActions.CREATE_MESSAGE, RbacActions.ATTACH_FILES],
      );
      expect(result.messageId).toBe('message-1');
      expect(result.clipId).toBe('clip-1');
      expect(result.destination).toBe('channel');
      expect(eventEmitter.emitAsync).toHaveBeenCalledWith(CLIP_MESSAGE_CREATE, {
        authorId: 'user-123',
        fileId: 'file-1',
        durationSeconds: 60,
        sizeMB: 10,
        destination: 'channel',
        targetChannelId: 'channel-1',
        targetDirectMessageGroupId: undefined,
      });
    });

    it('refuses to share to a channel where the user may not post files', async () => {
      mockDatabaseService.replayClip.findFirst.mockResolvedValue({
        id: 'clip-1',
        fileId: 'file-1',
        userId: 'user-123',
        durationSeconds: 60,
        file: { id: 'file-1', size: 1024 },
      });
      mockDatabaseService.channel.findUnique.mockResolvedValue({
        id: 'channel-1',
        communityId: 'community-1',
      });
      permissionsService.userHasChannelActions.mockResolvedValue(false);

      await expect(
        service.shareClip('user-123', 'clip-1', {
          destination: 'channel',
          targetChannelId: 'channel-1',
        }),
      ).rejects.toThrow(ForbiddenException);
      expect(eventEmitter.emitAsync).not.toHaveBeenCalled();
    });

    it('refuses to share to a slow-mode channel before creating the clip message', async () => {
      mockDatabaseService.replayClip.findFirst.mockResolvedValue({
        id: 'clip-1',
        fileId: 'file-1',
        userId: 'user-123',
        durationSeconds: 60,
        file: { id: 'file-1', size: 1024 },
      });
      mockDatabaseService.channel.findUnique.mockResolvedValue({
        id: 'channel-1',
        communityId: 'community-1',
      });
      permissionsService.userHasChannelActions.mockResolvedValue(true);

      // The real listener backs the emitter: a clip is refused by the same
      // post() as any message.
      const post = jest
        .fn()
        .mockRejectedValue(new ForbiddenException('Slowmode is enabled'));
      const listener = new ClipMessageListener({
        post,
      } as unknown as MessagePostService);
      eventEmitter.emitAsync.mockImplementation((_event, payload) =>
        listener
          .handleClipMessageCreate(payload as ClipMessageCreateEvent)
          .then((result) => [result]),
      );

      await expect(
        service.shareClip('user-123', 'clip-1', {
          destination: 'channel',
          targetChannelId: 'channel-1',
        }),
      ).rejects.toThrow(ForbiddenException);

      expect(post).toHaveBeenCalledWith(
        expect.objectContaining({ to: { channelId: 'channel-1' } }),
      );
    });

    it('should share clip to DM', async () => {
      const clip = {
        id: 'clip-1',
        fileId: 'file-1',
        userId: 'user-123',
        durationSeconds: 30,
        file: {
          id: 'file-1',
          size: 5242880, // 5MB
        },
      };

      mockDatabaseService.replayClip.findFirst.mockResolvedValue(clip);
      mockDatabaseService.directMessageGroupMember.findFirst.mockResolvedValue({
        id: 'dm-member-1',
        groupId: 'dm-group-1',
        userId: 'user-123',
      });
      eventEmitter.emitAsync.mockResolvedValue([{ messageId: 'message-1' }]);

      const result = await service.shareClip('user-123', 'clip-1', {
        destination: 'dm',
        targetDirectMessageGroupId: 'dm-group-1',
      });

      expect(result.messageId).toBe('message-1');
      expect(result.destination).toBe('dm');
      expect(eventEmitter.emitAsync).toHaveBeenCalledWith(CLIP_MESSAGE_CREATE, {
        authorId: 'user-123',
        fileId: 'file-1',
        durationSeconds: 30,
        sizeMB: 5,
        destination: 'dm',
        targetChannelId: undefined,
        targetDirectMessageGroupId: 'dm-group-1',
      });
    });

    it('should throw NotFoundException when clip not found', async () => {
      mockDatabaseService.replayClip.findFirst.mockResolvedValue(null);

      await expect(
        service.shareClip('user-123', 'nonexistent', {
          destination: 'channel',
          targetChannelId: 'channel-1',
        }),
      ).rejects.toThrow(NotFoundException);
    });
  });
});
