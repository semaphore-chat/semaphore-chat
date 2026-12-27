import {
  ConflictException,
  ForbiddenException,
  HttpException,
  HttpStatus,
  Inject,
  Injectable,
  Logger,
  NotFoundException,
  ServiceUnavailableException,
} from '@nestjs/common';
import { EventEmitter2 } from '@nestjs/event-emitter';
import { ChannelType } from '@prisma/client';
import { ErrorCode } from '@semaphore-chat/shared';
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
 * Takes a place in the channel's window: a hash of the window's `id` and its
 * count `n`, which expires with the window. Answers {taken, id}. A key that
 * somehow has no expiry gets one, so a stuck counter heals.
 * ARGV: id for a new window, window in ms, limit.
 */
const TAKE_PLACE_SCRIPT = `
redis.call('HSETNX', KEYS[1], 'id', ARGV[1])
if redis.call('PTTL', KEYS[1]) < 0 then
  redis.call('PEXPIRE', KEYS[1], ARGV[2])
end
if tonumber(redis.call('HGET', KEYS[1], 'n') or '0') >= tonumber(ARGV[3]) then
  return {0, ''}
end
redis.call('HINCRBY', KEYS[1], 'n', 1)
return {1, redis.call('HGET', KEYS[1], 'id')}
`;

/**
 * Gives a place and the cooldown back, only if they are still this press's: by
 * now the window may have ended (never create or count down another one) and
 * the cooldown may belong to a later press.
 * KEYS: cooldown, window. ARGV: press id, window id.
 */
const GIVE_BACK_SCRIPT = `
if redis.call('GET', KEYS[1]) == ARGV[1] then
  redis.call('DEL', KEYS[1])
end
if redis.call('HGET', KEYS[2], 'id') == ARGV[2] then
  redis.call('HINCRBY', KEYS[2], 'n', -1)
end
`;

/** What a press holds in Redis, to give back if it is refused after all. */
interface Turn {
  pressId: string;
  windowId: string;
}

/** A place in a channel's window, and which window it was. */
export interface ChannelPlace {
  taken: boolean;
  windowId: string;
}

/** Takes one place in the channel's 15-in-10-seconds window. */
export async function takeChannelPlace(
  redis: Redis,
  channelId: string,
): Promise<ChannelPlace> {
  const [taken, windowId] = (await redis.eval(
    TAKE_PLACE_SCRIPT,
    1,
    roomKey(channelId),
    randomUUID(),
    SOUNDBOARD_CHANNEL_WINDOW_SECONDS * 1000,
    SOUNDBOARD_CHANNEL_LIMIT,
  )) as [number, string];
  return { taken: taken === 1, windowId };
}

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
    private readonly permissionsService: PermissionsService,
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

    await this.assertMaySound(userId, channelId);

    // Limits after the checks above, so those refusals cost nothing
    const turn = await this.takeTurn(userId, channelId);

    // Presence can be registered without joining the call (POST
    // voice-presence/join), so ask LiveKit too. When it can't say, presence
    // stands.
    const audience = await this.livekitService.soundboardAudience(
      channelId,
      userId,
    );
    try {
      if (audience && !audience.senderConnected) throw this.notInCall();
      // The lookup can take a second: a mute, deafen or timeout may have
      // landed meanwhile
      await this.assertMaySound(userId, channelId);
      await this.assertNotTimedOut(userId, channel.communityId);
    } catch (error) {
      if (turn) await this.giveBackTurn(userId, channelId, turn);
      throw error;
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
   * clients stop only a play of that user. Someone who isn't in the call has
   * nothing playing there, so nothing is sent.
   */
  async stop(userId: string, channelId: string, playId: string): Promise<void> {
    if (!(await this.presenceOf(userId, channelId))) return;
    this.eventEmitter.emit(RoomEvents.SOUNDBOARD_SOUND_STOPPED, {
      playId,
      channelId,
      userId,
    } satisfies SoundboardSoundStoppedEvent);
  }

  /** In the call, not server-muted, not deafened; or it throws. */
  private async assertMaySound(
    userId: string,
    channelId: string,
  ): Promise<void> {
    const presence = await this.presenceOf(userId, channelId);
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
  }

  /**
   * RBAC's SPEAK already refused a timeout that stood when the press arrived;
   * this catches one set since. Nobody can time out an instance owner.
   */
  private async assertNotTimedOut(
    userId: string,
    communityId: string,
  ): Promise<void> {
    if (await this.permissionsService.getActiveTimeout(userId, communityId)) {
      throw new ForbiddenException('You are timed out in this community');
    }
  }

  /** Presence lives in Redis: without it nobody can be shown to be in a call. */
  private async presenceOf(userId: string, channelId: string) {
    try {
      return await this.voicePresenceService.getUserPresence(channelId, userId);
    } catch (error) {
      this.logger.warn(`Soundboard cannot read presence: ${String(error)}`);
      throw new ServiceUnavailableException(
        'The soundboard is unavailable right now',
      );
    }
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
   * 429. A refused press keeps neither. If these commands fail the press goes
   * through unlimited (null); with Redis down altogether it never gets here,
   * because presence can't be read (503).
   */
  private async takeTurn(
    userId: string,
    channelId: string,
  ): Promise<Turn | null> {
    const pressId = randomUUID();
    let windowId = '';
    let retryAfterMs: number | null = null;
    try {
      const claimed = await this.redis.set(
        cooldownKey(userId),
        pressId,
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
        const place = await takeChannelPlace(this.redis, channelId);
        windowId = place.windowId;
        if (!place.taken) {
          retryAfterMs = await this.remainingMs(
            key,
            SOUNDBOARD_CHANNEL_WINDOW_SECONDS * 1000,
          );
          await this.redis.del(cooldownKey(userId));
        }
      }
    } catch (error) {
      this.logger.warn(`Soundboard limit failed open: ${String(error)}`);
      return null;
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
    return { pressId, windowId };
  }

  private async remainingMs(key: string, windowMs: number): Promise<number> {
    const ttl = await this.redis.pttl(key);
    return ttl > 0 ? ttl : windowMs;
  }

  private async giveBackTurn(
    userId: string,
    channelId: string,
    { pressId, windowId }: Turn,
  ): Promise<void> {
    try {
      await this.redis.eval(
        GIVE_BACK_SCRIPT,
        2,
        cooldownKey(userId),
        roomKey(channelId),
        pressId,
        windowId,
      );
    } catch (error) {
      this.logger.warn(`Soundboard limit not released: ${String(error)}`);
    }
  }
}
