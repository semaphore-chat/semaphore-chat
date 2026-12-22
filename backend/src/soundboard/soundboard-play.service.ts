import {
  ConflictException,
  ForbiddenException,
  HttpException,
  HttpStatus,
  Inject,
  Injectable,
  Logger,
  NotFoundException,
} from '@nestjs/common';
import { EventEmitter2 } from '@nestjs/event-emitter';
import { ChannelType } from '@prisma/client';
import { ErrorCode } from '@semaphore-chat/shared';
import { randomUUID } from 'node:crypto';
import type Redis from 'ioredis';
import { DatabaseService } from '@/database/database.service';
import { LivekitService } from '@/livekit/livekit.service';
import { REDIS_CLIENT } from '@/redis/redis.constants';
import {
  RoomEvents,
  SoundboardSoundPlayedEvent,
  SoundboardSoundStoppedEvent,
} from '@/rooms/room-subscription.events';
import { VoicePresenceService } from '@/voice-presence/voice-presence.service';
import type { SoundboardSoundPlayedPayloadDto } from '@/websocket/dto/socket-events.dto';
import type { PlaySoundboardSoundDto } from './dto/play-soundboard-sound.dto';

/** One press per user in this long. */
export const SOUNDBOARD_USER_COOLDOWN_MS = 1000;
/** Presses in one channel, all users together, per window. */
export const SOUNDBOARD_CHANNEL_LIMIT = 15;
export const SOUNDBOARD_CHANNEL_WINDOW_SECONDS = 10;

const cooldownKey = (userId: string) => `soundboard:cd:${userId}`;
const roomKey = (channelId: string) => `soundboard:room:${channelId}`;

/**
 * Playing soundboard sounds in a call: the server only checks the press and
 * tells the channel's room; no audio goes through it. Who may press at all
 * (SPEAK and READ_SOUNDBOARD_SOUND) is the controller's RBAC.
 */
@Injectable()
export class SoundboardPlayService {
  private readonly logger = new Logger(SoundboardPlayService.name);

  constructor(
    private readonly databaseService: DatabaseService,
    private readonly voicePresenceService: VoicePresenceService,
    private readonly livekitService: LivekitService,
    private readonly eventEmitter: EventEmitter2,
    @Inject(REDIS_CLIENT) private readonly redis: Redis,
  ) {}

  async play(
    userId: string,
    channelId: string,
    dto: PlaySoundboardSoundDto,
  ): Promise<SoundboardSoundPlayedPayloadDto> {
    const channel = await this.databaseService.channel.findUnique({
      where: { id: channelId },
      select: { type: true, communityId: true },
    });
    if (!channel || channel.type !== ChannelType.VOICE) {
      throw new NotFoundException('Voice channel not found');
    }
    const sound = await this.databaseService.soundboardSound.findUnique({
      where: { id: dto.soundId },
    });
    // Another community's sound answers like one that doesn't exist
    if (!sound || sound.communityId !== channel.communityId) {
      throw new NotFoundException('Sound not found');
    }

    const presence = await this.voicePresenceService.getUserPresence(
      channelId,
      userId,
    );
    if (!presence) throw this.notInCall();
    // Not left to RBAC's SPEAK: an instance owner skips it
    if (await this.voicePresenceService.isServerMuted(channelId, userId)) {
      throw new ForbiddenException({
        statusCode: HttpStatus.FORBIDDEN,
        message: 'You are server-muted in this channel',
        error: 'Forbidden',
        errorCode: ErrorCode.SOUNDBOARD_SERVER_MUTED,
      });
    }
    if (presence.isDeafened) {
      throw new ConflictException({
        statusCode: HttpStatus.CONFLICT,
        message: "You can't play sounds while deafened",
        error: 'Conflict',
        errorCode: ErrorCode.SOUNDBOARD_DEAFENED,
      });
    }

    // Limits after the checks above, so those refusals cost nothing
    await this.takeTurn(userId, channelId);

    // Presence can be registered without joining the call (POST
    // voice-presence/join), so ask LiveKit too. When it can't say, presence
    // stands.
    const audience = await this.livekitService.soundboardAudience(
      channelId,
      userId,
    );
    if (audience && !audience.senderConnected) {
      await this.giveBackTurn(userId, channelId);
      throw this.notInCall();
    }

    const payload: SoundboardSoundPlayedPayloadDto = {
      playId: randomUUID(),
      channelId,
      communityId: channel.communityId,
      userId,
      soundId: sound.id,
      fileId: sound.fileId,
      name: sound.name,
      emoji: sound.emoji,
      // One carrier per play, so nobody hears it twice
      carrier:
        dto.canSendTrack && audience?.hasLegacyListener ? 'track' : 'event',
    };
    this.eventEmitter.emit(
      RoomEvents.SOUNDBOARD_SOUND_PLAYED,
      payload satisfies SoundboardSoundPlayedEvent,
    );
    return payload;
  }

  /**
   * Nothing is stored about a play: the event carries the caller's own id, and
   * clients stop only a play of that user.
   */
  stop(userId: string, channelId: string, playId: string): void {
    this.eventEmitter.emit(RoomEvents.SOUNDBOARD_SOUND_STOPPED, {
      playId,
      channelId,
      userId,
    } satisfies SoundboardSoundStoppedEvent);
  }

  private notInCall(): ConflictException {
    return new ConflictException({
      statusCode: HttpStatus.CONFLICT,
      message: 'You are not in this call',
      error: 'Conflict',
      errorCode: ErrorCode.SOUNDBOARD_NOT_IN_CALL,
    });
  }

  /**
   * Claim the user's cooldown and a place in the channel's window, or answer
   * 429. A refused press keeps neither. Lets the press through when Redis
   * fails.
   */
  private async takeTurn(userId: string, channelId: string): Promise<void> {
    let retryAfterMs: number | null = null;
    try {
      const claimed = await this.redis.set(
        cooldownKey(userId),
        '1',
        'PX',
        SOUNDBOARD_USER_COOLDOWN_MS,
        'NX',
      );
      if (!claimed) {
        retryAfterMs = await this.remainingMs(
          cooldownKey(userId),
          SOUNDBOARD_USER_COOLDOWN_MS,
        );
      } else {
        const key = roomKey(channelId);
        // SET NX then INCR in one transaction: the window starts at its first
        // press and the counter can't be left without an expiry
        const results = await this.redis
          .multi()
          .set(key, 0, 'EX', SOUNDBOARD_CHANNEL_WINDOW_SECONDS, 'NX')
          .incr(key)
          .exec();
        if (Number(results?.[1]?.[1]) > SOUNDBOARD_CHANNEL_LIMIT) {
          retryAfterMs = await this.remainingMs(
            key,
            SOUNDBOARD_CHANNEL_WINDOW_SECONDS * 1000,
          );
          await this.redis.del(cooldownKey(userId));
        }
      }
    } catch (error) {
      this.logger.warn(`Soundboard limit failed open: ${String(error)}`);
      return;
    }
    if (retryAfterMs !== null) {
      throw new HttpException(
        {
          statusCode: HttpStatus.TOO_MANY_REQUESTS,
          message: 'Too many sounds, wait a moment',
          error: 'Too Many Requests',
          errorCode: ErrorCode.RATE_LIMITED,
          retryAfterMs,
        },
        HttpStatus.TOO_MANY_REQUESTS,
      );
    }
  }

  private async remainingMs(key: string, windowMs: number): Promise<number> {
    const ttl = await this.redis.pttl(key);
    return ttl > 0 ? ttl : windowMs;
  }

  private async giveBackTurn(userId: string, channelId: string): Promise<void> {
    try {
      await this.redis
        .multi()
        .del(cooldownKey(userId))
        .decr(roomKey(channelId))
        .exec();
    } catch (error) {
      this.logger.warn(`Soundboard limit not released: ${String(error)}`);
    }
  }
}
