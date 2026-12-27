import { Inject, Injectable, Logger, OnModuleDestroy } from '@nestjs/common';
import { EventEmitter2, OnEvent } from '@nestjs/event-emitter';
import { ChannelType, RbacActions } from '@prisma/client';
import { randomUUID } from 'node:crypto';
import type Redis from 'ioredis';
import { DatabaseService } from '@/database/database.service';
import { LivekitService } from '@/livekit/livekit.service';
import { PermissionsService } from '@/roles/permissions.service';
import { REDIS_CLIENT } from '@/redis/redis.constants';
import {
  RoomEvents,
  SoundboardSoundPlayedEvent,
  SoundboardSoundStoppedEvent,
} from '@/rooms/room-subscription.events';
import {
  VOICE_USER_JOINED,
  VoiceUserJoinedEvent,
} from '@/common/events/voice-presence.events';
import { VoicePresenceService } from '@/voice-presence/voice-presence.service';
import type { SoundboardSoundPlayedPayloadDto } from '@/websocket/dto/socket-events.dto';
import { takeChannelPlace } from './soundboard-play.service';

/** A deafened app reports that just after joining; settle first. */
export const ENTRANCE_SETTLE_MS = 1_000;
/** The server cuts an entrance sound after this long. */
export const ENTRANCE_MAX_MS = 6_000;
/** At most one entrance sound per person in this long, in any channel. */
export const ENTRANCE_COOLDOWN_MS = 10_000;

const cooldownKey = (userId: string) => `entrance:cd:${userId}`;

/**
 * Plays a member's entrance sound when they really join a voice channel: the
 * same `soundboardSoundPlayed` event as a press, marked `entrance: true`, then
 * stops that play after 6 seconds.
 */
@Injectable()
export class EntranceSoundService implements OnModuleDestroy {
  private readonly logger = new Logger(EntranceSoundService.name);
  private readonly timers = new Map<NodeJS.Timeout, () => void>();
  private stopped = false;

  constructor(
    private readonly databaseService: DatabaseService,
    private readonly eventEmitter: EventEmitter2,
    private readonly voicePresenceService: VoicePresenceService,
    private readonly permissionsService: PermissionsService,
    private readonly livekitService: LivekitService,
    @Inject(REDIS_CLIENT) private readonly redis: Redis,
  ) {}

  @OnEvent(VOICE_USER_JOINED)
  async onJoined({ userId, channelId }: VoiceUserJoinedEvent): Promise<void> {
    if (this.stopped) return;
    try {
      const channel = await this.databaseService.channel.findUnique({
        where: { id: channelId },
        select: { type: true, communityId: true },
      });
      if (!channel || channel.type !== ChannelType.VOICE) return;
      if (!(await this.chosenSound(userId, channel.communityId))) return;

      if (!(await this.wait(ENTRANCE_SETTLE_MS))) return;

      const audience = await this.livekitService.soundboardAudience(
        channelId,
        userId,
      );
      if (this.stopped || !audience?.senderConnected) return;

      const sound = await this.chosenSound(userId, channel.communityId);
      if (!sound) return;

      if (await this.voicePresenceService.recentlyLeft(channelId, userId)) {
        return;
      }

      const presence = await this.voicePresenceService.getUserPresence(
        channelId,
        userId,
      );
      if (!presence || presence.isDeafened || presence.isServerMuted) return;

      if (await this.voicePresenceService.isServerMuted(channelId, userId)) {
        return;
      }

      const allowed = await this.permissionsService.userHasChannelActions(
        userId,
        channelId,
        [
          RbacActions.JOIN_CHANNEL,
          RbacActions.SPEAK,
          RbacActions.READ_SOUNDBOARD_SOUND,
        ],
      );
      if (!allowed) return;

      if (
        await this.permissionsService.getActiveTimeout(
          userId,
          channel.communityId,
        )
      ) {
        return;
      }

      const claimed = await this.redis.set(
        cooldownKey(userId),
        '1',
        'PX',
        ENTRANCE_COOLDOWN_MS,
        'NX',
      );
      if (!claimed) return;

      const place = await takeChannelPlace(this.redis, channelId);
      if (!place.taken) return;

      if (this.stopped) return;
      const payload: SoundboardSoundPlayedPayloadDto = {
        playId: randomUUID(),
        channelId,
        communityId: channel.communityId,
        userId,
        soundId: sound.id,
        fileId: sound.fileId,
        name: sound.name,
        emoji: sound.emoji,
        carrier: 'event',
        entrance: true,
      };
      this.eventEmitter.emit(
        RoomEvents.SOUNDBOARD_SOUND_PLAYED,
        payload satisfies SoundboardSoundPlayedEvent,
      );

      if (this.stopped) return;
      const timer = setTimeout(() => {
        this.timers.delete(timer);
        this.eventEmitter.emit(RoomEvents.SOUNDBOARD_SOUND_STOPPED, {
          playId: payload.playId,
          channelId,
          userId,
        } satisfies SoundboardSoundStoppedEvent);
      }, ENTRANCE_MAX_MS);
      this.timers.set(timer, () => {});
    } catch (error) {
      this.logger.warn(
        `Entrance sound not played for ${userId} in ${channelId}: ${String(error)}`,
      );
    }
  }

  onModuleDestroy(): void {
    this.stopped = true;
    for (const [timer, cancel] of this.timers) {
      clearTimeout(timer);
      cancel();
    }
    this.timers.clear();
  }

  private async chosenSound(userId: string, communityId: string) {
    const row = await this.databaseService.entranceSound.findUnique({
      where: { userId_communityId: { userId, communityId } },
      select: {
        sound: { select: { id: true, fileId: true, name: true, emoji: true } },
      },
    });
    return row?.sound ?? null;
  }

  /** Waits the settle time; false when the module stopped meanwhile. */
  private wait(ms: number): Promise<boolean> {
    if (this.stopped) return Promise.resolve(false);
    return new Promise((resolve) => {
      const timer = setTimeout(() => {
        this.timers.delete(timer);
        resolve(true);
      }, ms);
      this.timers.set(timer, () => resolve(false));
    });
  }
}
