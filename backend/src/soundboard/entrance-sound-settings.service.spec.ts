import { TestBed } from '@suites/unit';
import type { Mocked } from '@suites/doubles.jest';
import { ForbiddenException, NotFoundException } from '@nestjs/common';
import { EventEmitter2 } from '@nestjs/event-emitter';
import { InstanceRole } from '@prisma/client';
import { DatabaseService } from '@/database/database.service';
import { PermissionsService } from '@/roles/permissions.service';
import { RoomEvents } from '@/rooms/room-subscription.events';
import { createMockDatabase } from '@/test-utils';
import { EntranceSoundSettingsService } from './entrance-sound-settings.service';

describe('EntranceSoundSettingsService', () => {
  const userId = 'user-1';
  const communityId = 'community-1';
  const soundId = 'sound-1';

  let service: EntranceSoundSettingsService;
  let database: ReturnType<typeof createMockDatabase>;
  let permissions: Mocked<PermissionsService>;
  let events: Mocked<EventEmitter2>;

  beforeEach(async () => {
    database = createMockDatabase();
    const { unit, unitRef } = await TestBed.solitary(
      EntranceSoundSettingsService,
    )
      .mock(DatabaseService)
      .final(database)
      .compile();
    service = unit;
    permissions = unitRef.get(PermissionsService);
    events = unitRef.get(EventEmitter2);

    database.membership.findUnique.mockResolvedValue({ id: 'membership-1' });
    database.user.findUnique.mockResolvedValue({ role: InstanceRole.USER });
    database.entranceSound.findUnique.mockResolvedValue(null);
    database.entranceSound.deleteMany.mockResolvedValue({ count: 0 });
    database.entranceSound.upsert.mockResolvedValue({});
    database.soundboardSound.findUnique.mockResolvedValue({
      id: soundId,
      communityId,
    });
    permissions.verifyActionsForUserAndResource.mockResolvedValue(true);
  });

  afterEach(() => {
    jest.clearAllMocks();
  });

  describe('getEntranceSound', () => {
    it('answers null and not deleted when nothing is stored', async () => {
      await expect(
        service.getEntranceSound(userId, communityId),
      ).resolves.toEqual({ communityId, soundId: null, soundDeleted: false });
    });

    it('answers the stored sound', async () => {
      database.entranceSound.findUnique.mockResolvedValue({ soundId });
      await expect(
        service.getEntranceSound(userId, communityId),
      ).resolves.toEqual({ communityId, soundId, soundDeleted: false });
    });

    it('answers a deleted sound as null, flagged', async () => {
      database.entranceSound.findUnique.mockResolvedValue({ soundId: null });
      await expect(
        service.getEntranceSound(userId, communityId),
      ).resolves.toEqual({ communityId, soundId: null, soundDeleted: true });
    });

    it('404s someone who is not a member', async () => {
      database.membership.findUnique.mockResolvedValue(null);
      await expect(
        service.getEntranceSound(userId, communityId),
      ).rejects.toThrow(NotFoundException);
      expect(database.entranceSound.findUnique).not.toHaveBeenCalled();
    });
  });

  describe('setEntranceSound', () => {
    const set = (sound: string | null) =>
      service.setEntranceSound(userId, communityId, sound);

    it('picks a sound and tells the caller', async () => {
      await expect(set(soundId)).resolves.toEqual({
        communityId,
        soundId,
        soundDeleted: false,
      });
      expect(database.entranceSound.upsert).toHaveBeenCalledWith({
        where: { userId_communityId: { userId, communityId } },
        create: { userId, communityId, soundId },
        update: { soundId },
      });
      expect(events.emit).toHaveBeenCalledWith(
        RoomEvents.ENTRANCE_SOUND_UPDATED,
        {
          userId,
          communityId,
          soundId,
          soundDeleted: false,
        },
      );
    });

    it('changes a picked sound', async () => {
      database.entranceSound.findUnique.mockResolvedValue({
        soundId: 'old-sound',
      });
      await set(soundId);
      expect(database.entranceSound.upsert).toHaveBeenCalled();
      expect(events.emit).toHaveBeenCalledTimes(1);
    });

    it('does nothing when the same sound is picked again', async () => {
      database.entranceSound.findUnique.mockResolvedValue({ soundId });
      await expect(set(soundId)).resolves.toEqual({
        communityId,
        soundId,
        soundDeleted: false,
      });
      expect(database.entranceSound.upsert).not.toHaveBeenCalled();
      expect(events.emit).not.toHaveBeenCalled();
    });

    it('replaces a deleted sound', async () => {
      database.entranceSound.findUnique.mockResolvedValue({ soundId: null });
      await set(soundId);
      expect(database.entranceSound.upsert).toHaveBeenCalled();
      expect(events.emit).toHaveBeenCalledWith(
        RoomEvents.ENTRANCE_SOUND_UPDATED,
        expect.objectContaining({ userId, soundId, soundDeleted: false }),
      );
    });

    it('clears with null by deleting the row and telling the caller', async () => {
      database.entranceSound.deleteMany.mockResolvedValue({ count: 1 });
      await expect(set(null)).resolves.toEqual({
        communityId,
        soundId: null,
        soundDeleted: false,
      });
      expect(database.entranceSound.deleteMany).toHaveBeenCalledWith({
        where: { userId, communityId },
      });
      expect(events.emit).toHaveBeenCalledWith(
        RoomEvents.ENTRANCE_SOUND_UPDATED,
        {
          userId,
          communityId,
          soundId: null,
          soundDeleted: false,
        },
      );
    });

    it('sends nothing when null was already the state', async () => {
      await expect(set(null)).resolves.toEqual({
        communityId,
        soundId: null,
        soundDeleted: false,
      });
      expect(database.entranceSound.deleteMany).toHaveBeenCalled();
      expect(events.emit).not.toHaveBeenCalled();
    });

    it('404s another community’s sound', async () => {
      database.soundboardSound.findUnique.mockResolvedValue({
        id: soundId,
        communityId: 'other-community',
      });
      await expect(set(soundId)).rejects.toThrow(NotFoundException);
      expect(database.entranceSound.upsert).not.toHaveBeenCalled();
      expect(events.emit).not.toHaveBeenCalled();
    });

    it('404s an unknown sound', async () => {
      database.soundboardSound.findUnique.mockResolvedValue(null);
      await expect(set(soundId)).rejects.toThrow(NotFoundException);
      expect(events.emit).not.toHaveBeenCalled();
    });

    it('403s a member without the soundboard right who is not an owner', async () => {
      permissions.verifyActionsForUserAndResource.mockResolvedValue(false);
      await expect(set(soundId)).rejects.toThrow(ForbiddenException);
      expect(database.soundboardSound.findUnique).not.toHaveBeenCalled();
      expect(database.entranceSound.upsert).not.toHaveBeenCalled();
      expect(events.emit).not.toHaveBeenCalled();
    });

    it('lets an instance owner who is a member pick a sound without the soundboard right', async () => {
      database.user.findUnique.mockResolvedValue({ role: InstanceRole.OWNER });
      permissions.verifyActionsForUserAndResource.mockResolvedValue(false);

      await expect(set(soundId)).resolves.toEqual({
        communityId,
        soundId,
        soundDeleted: false,
      });
      expect(database.entranceSound.upsert).toHaveBeenCalled();
      expect(
        permissions.verifyActionsForUserAndResource,
      ).not.toHaveBeenCalled();
    });

    it('still lets none be picked without the soundboard right', async () => {
      permissions.verifyActionsForUserAndResource.mockResolvedValue(false);
      database.entranceSound.deleteMany.mockResolvedValue({ count: 1 });
      await expect(set(null)).resolves.toEqual({
        communityId,
        soundId: null,
        soundDeleted: false,
      });
      expect(
        permissions.verifyActionsForUserAndResource,
      ).not.toHaveBeenCalled();
      expect(events.emit).toHaveBeenCalledTimes(1);
    });

    it('404s a membership that disappeared before the write', async () => {
      database.entranceSound.upsert.mockRejectedValue({ code: 'P2003' });
      await expect(set(soundId)).rejects.toThrow(NotFoundException);
      expect(events.emit).not.toHaveBeenCalled();
    });

    it('404s someone who is not a member', async () => {
      database.membership.findUnique.mockResolvedValue(null);
      await expect(set(soundId)).rejects.toThrow(NotFoundException);
      expect(database.entranceSound.upsert).not.toHaveBeenCalled();
      expect(events.emit).not.toHaveBeenCalled();
    });
  });
});
