import {
  ForbiddenException,
  Injectable,
  NotFoundException,
} from '@nestjs/common';
import { EventEmitter2 } from '@nestjs/event-emitter';
import { InstanceRole, RbacActions } from '@prisma/client';
import { DatabaseService } from '@/database/database.service';
import { RbacResourceType } from '@/auth/rbac-resource.decorator';
import { PermissionsService } from '@/roles/permissions.service';
import {
  EntranceSoundUpdatedEvent,
  RoomEvents,
} from '@/rooms/room-subscription.events';
import { isPrismaError } from '@/common/utils/prisma.utils';
import { EntranceSoundDto } from './dto/entrance-sound.dto';

/**
 * Stores which soundboard sound a member's joining plays in a community's voice
 * channels. The caller's own choice only; other devices are told through
 * `ENTRANCE_SOUND_UPDATED`.
 */
@Injectable()
export class EntranceSoundSettingsService {
  constructor(
    private readonly databaseService: DatabaseService,
    private readonly permissionsService: PermissionsService,
    private readonly eventEmitter: EventEmitter2,
  ) {}

  async getEntranceSound(
    userId: string,
    communityId: string,
  ): Promise<EntranceSoundDto> {
    await this.assertMember(userId, communityId);
    const row = await this.databaseService.entranceSound.findUnique({
      where: { userId_communityId: { userId, communityId } },
      select: { soundId: true },
    });
    return this.toDto(communityId, row);
  }

  async setEntranceSound(
    userId: string,
    communityId: string,
    soundId: string | null,
  ): Promise<EntranceSoundDto> {
    await this.assertMember(userId, communityId);

    if (soundId === null) {
      const { count } = await this.databaseService.entranceSound.deleteMany({
        where: { userId, communityId },
      });
      const dto: EntranceSoundDto = {
        communityId,
        soundId: null,
        soundDeleted: false,
      };
      if (count > 0) this.announce(userId, dto);
      return dto;
    }

    const user = await this.databaseService.user.findUnique({
      where: { id: userId },
      select: { role: true },
    });
    const allowed =
      user?.role === InstanceRole.OWNER ||
      (await this.permissionsService.verifyActionsForUserAndResource(
        userId,
        communityId,
        RbacResourceType.COMMUNITY,
        [RbacActions.READ_SOUNDBOARD_SOUND],
      ));
    if (!allowed) {
      throw new ForbiddenException(
        'You cannot use the soundboard in this community',
      );
    }

    const sound = await this.databaseService.soundboardSound.findUnique({
      where: { id: soundId },
      select: { id: true, communityId: true },
    });
    // Another community's sound answers like one that doesn't exist
    if (!sound || sound.communityId !== communityId) {
      throw new NotFoundException('Soundboard sound not found');
    }

    const existing = await this.databaseService.entranceSound.findUnique({
      where: { userId_communityId: { userId, communityId } },
      select: { soundId: true },
    });
    const dto: EntranceSoundDto = {
      communityId,
      soundId,
      soundDeleted: false,
    };
    if (existing && existing.soundId === soundId) return dto;

    try {
      await this.databaseService.entranceSound.upsert({
        where: { userId_communityId: { userId, communityId } },
        create: { userId, communityId, soundId },
        update: { soundId },
      });
    } catch (error) {
      // The membership can be removed between the check and the write
      if (isPrismaError(error, 'P2003')) {
        throw new NotFoundException('Community membership not found');
      }
      throw error;
    }
    this.announce(userId, dto);
    return dto;
  }

  /** The choice lives with the membership; a server owner without one has none. */
  private async assertMember(
    userId: string,
    communityId: string,
  ): Promise<void> {
    const membership = await this.databaseService.membership.findUnique({
      where: { userId_communityId: { userId, communityId } },
      select: { id: true },
    });
    if (!membership) {
      throw new NotFoundException('Community membership not found');
    }
  }

  private toDto(
    communityId: string,
    row: { soundId: string | null } | null,
  ): EntranceSoundDto {
    if (!row) return { communityId, soundId: null, soundDeleted: false };
    if (row.soundId === null) {
      return { communityId, soundId: null, soundDeleted: true };
    }
    return { communityId, soundId: row.soundId, soundDeleted: false };
  }

  private announce(userId: string, dto: EntranceSoundDto): void {
    this.eventEmitter.emit(RoomEvents.ENTRANCE_SOUND_UPDATED, {
      userId,
      ...dto,
    } satisfies EntranceSoundUpdatedEvent);
  }
}
