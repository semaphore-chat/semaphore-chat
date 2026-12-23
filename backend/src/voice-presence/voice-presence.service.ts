import type { VoicePresenceUser as VoicePresenceUserDto } from '@semaphore-chat/shared';
import {
  ConflictException,
  ForbiddenException,
  Injectable,
  Logger,
  Inject,
} from '@nestjs/common';
import { EventEmitter2 } from '@nestjs/event-emitter';
import { REDIS_CLIENT } from '@/redis/redis.constants';
import Redis from 'ioredis';
import { WebsocketService } from '@/websocket/websocket.service';
import { ServerEvents } from '@semaphore-chat/shared';
import { DatabaseService } from '@/database/database.service';
import { ChannelAccessService } from '@/roles/channel-access.service';
import { LivekitService } from '@/livekit/livekit.service';
import { assertNotBlockedInDm } from '@/common/utils/user-block.utils';
import {
  VOICE_USER_LEFT,
  VoiceUserLeftEvent,
} from '@/common/events/voice-presence.events';
import {
  DM_CALL_ANSWERED,
  DM_CALL_DECLINED,
  DM_CALL_ENDED,
  DM_CALL_STARTED,
  DmCallAnsweredEvent,
  DmCallDeclinedEvent,
  DmCallEndedEvent,
  DmCallStartedEvent,
} from '@/common/events/dm-call.events';
import { PUBLIC_USER_SELECT } from '@/common/constants/user-select.constant';
import { randomUUID } from 'node:crypto';
import { RoomName } from '@/common/utils/room-name.util';
import { Cron, CronExpression } from '@nestjs/schedule';

/**
 * Voice presence user data
 *
 * NOTE: We only store minimal state here now.
 * Media states (video, screen share, mic mute) are managed by LiveKit
 * and read directly from LiveKit participants on the frontend.
 *
 * We only store:
 * - User identity info (id, username, displayName, avatarUrl)
 * - joinedAt timestamp
 * - isDeafened (custom UI state not in LiveKit)
 * - sid (LiveKit participant session id, when the webhook told us)
 */
export interface VoicePresenceUser {
  id: string;
  username: string;
  displayName?: string;
  avatarUrl?: string;
  joinedAt: Date;
  isDeafened: boolean;
  isServerMuted: boolean;
  /**
   * LiveKit participant session id, when known. Set by the
   * participant_joined webhook so that a stale participant_left from an
   * older session (same identity, different sid) can be recognised and
   * ignored. Absent for REST-only presence.
   */
  sid?: string;
}

/**
 * Take an expired presence out of its sets, unless the user has rejoined since
 * it was read (their data key is back). Of two replicas only one is told 1.
 *
 * KEYS: user data, room members, user's rooms
 * ARGV: userId, roomId
 */
const REMOVE_EXPIRED_SCRIPT = `
if redis.call('EXISTS', KEYS[1]) == 1 then return 0 end
redis.call('SREM', KEYS[3], ARGV[2])
return redis.call('SREM', KEYS[2], ARGV[1])
`;

/**
 * Which expired entries to remove without asking LiveKit (`gone`: they left, or
 * are starting a new session).
 */
interface ExpiredOptions {
  gone?: string;
  /** A heartbeat of theirs is restoring the entry: leave it listed. */
  keep?: string;
}

/**
 * A voice user as it goes out on the socket: without `sid`, which is only for
 * matching webhooks, and with `joinedAt` as a string whether it came fresh or
 * back from Redis.
 */
function toWireVoiceUser(user: VoicePresenceUser): VoicePresenceUserDto {
  return {
    id: user.id,
    username: user.username,
    displayName: user.displayName,
    avatarUrl: user.avatarUrl,
    joinedAt: new Date(user.joinedAt).toISOString(),
    isDeafened: user.isDeafened,
    isServerMuted: user.isServerMuted,
  };
}

@Injectable()
export class VoicePresenceService {
  private readonly logger = new Logger(VoicePresenceService.name);
  // Channel voice keys
  private readonly VOICE_PRESENCE_USER_DATA_PREFIX = 'voice_presence:user';
  private readonly VOICE_PRESENCE_CHANNEL_MEMBERS_PREFIX =
    'voice_presence:channel';
  private readonly VOICE_PRESENCE_USER_CHANNELS_PREFIX =
    'voice_presence:user_channels';
  // DM voice keys
  private readonly DM_VOICE_PRESENCE_USER_DATA_PREFIX =
    'dm_voice_presence:user';
  private readonly DM_VOICE_PRESENCE_MEMBERS_PREFIX = 'dm_voice_presence:dm';
  private readonly DM_VOICE_PRESENCE_USER_DMS_PREFIX =
    'dm_voice_presence:user_dms';
  private readonly DM_VOICE_PRESENCE_DECLINES_PREFIX =
    'dm_voice_presence:declines';
  private readonly DM_VOICE_CALL_ID_PREFIX = 'dm_voice_presence:call_id';
  /**
   * How long a call's id is kept: longer than a push decline token lives
   * (60 s), so a token for this call stays checkable, and a new call
   * overwrites it.
   */
  private readonly DM_VOICE_CALL_ID_TTL = 120;
  // When the running call started, for the cancel pushes. Overwritten by the
  // next call and deleted when this one ends; a day outlives any lost end.
  // Stored as "<call id>:<start>": a backend that predates this key writes the
  // id but not the start, so another call's id marks a start left behind
  private readonly DM_VOICE_CALL_START_PREFIX = 'dm_voice_presence:call_start';
  private readonly DM_VOICE_CALL_START_TTL = 24 * 60 * 60;
  private readonly VOICE_PRESENCE_TTL = 90; // 90 seconds (3 missed heartbeats at 30s interval)
  // A moderator's server mute, per channel and user: it outlives the call
  private readonly VOICE_SERVER_MUTE_PREFIX = 'voice_server_mute';
  private readonly VOICE_SERVER_MUTE_TTL = 30 * 24 * 60 * 60; // 30 days

  constructor(
    @Inject(REDIS_CLIENT) private readonly redis: Redis,
    private readonly websocketService: WebsocketService,
    private readonly databaseService: DatabaseService,
    private readonly eventEmitter: EventEmitter2,
    private readonly channelAccessService: ChannelAccessService,
    private readonly livekitService: LivekitService,
  ) {}

  /** Remember (or lift) a moderator's server mute of a user in a channel. */
  async setServerMuted(
    channelId: string,
    userId: string,
    muted: boolean,
  ): Promise<void> {
    const key = `${this.VOICE_SERVER_MUTE_PREFIX}:${channelId}:${userId}`;
    if (muted) {
      await this.redis.set(key, '1', 'EX', this.VOICE_SERVER_MUTE_TTL);
    } else {
      await this.redis.del(key);
    }
  }

  /**
   * Whether a moderator's server mute stands. Fails open on a Redis blip, like
   * the rest of the voice checks: nobody's call breaks over it.
   */
  async isServerMuted(channelId: string, userId: string): Promise<boolean> {
    try {
      const value = await this.redis.get(
        `${this.VOICE_SERVER_MUTE_PREFIX}:${channelId}:${userId}`,
      );
      return value === '1';
    } catch (error) {
      this.logger.error(
        `Could not read the server mute of ${userId} in ${channelId}`,
        error,
      );
      return false;
    }
  }

  /**
   * One user's presence in a voice channel; null when they aren't in it.
   * Throws when Redis does.
   */
  async getUserPresence(
    channelId: string,
    userId: string,
  ): Promise<VoicePresenceUser | null> {
    const value = await this.redis.get(
      `${this.VOICE_PRESENCE_USER_DATA_PREFIX}:${channelId}:${userId}`,
    );
    return value ? (JSON.parse(value) as VoicePresenceUser) : null;
  }

  /**
   * Join a voice channel directly - called by frontend as belt-and-suspenders
   * alongside LiveKit webhooks. Ensures presence is registered even if
   * webhooks are delayed or misconfigured.
   */
  async joinVoiceChannelDirect(
    channelId: string,
    userId: string,
  ): Promise<void> {
    // Delegate to the same logic used by the webhook handler
    await this.handleWebhookChannelParticipantJoined(
      channelId,
      userId,
      undefined,
      undefined,
    );
  }

  /**
   * Leave a voice channel - called by LiveKit webhook handler
   *
   * When the webhook carries the departing participant's sid, a stored
   * presence record with a different sid belongs to a newer session (the
   * user rejoined, or another device took over the identity): the stale
   * leave is ignored so it can't wipe the new session's presence.
   */
  async leaveVoiceChannel(
    channelId: string,
    userId: string,
    sid?: string,
  ): Promise<void> {
    try {
      // Keys for Redis SET architecture
      const userDataKey = `${this.VOICE_PRESENCE_USER_DATA_PREFIX}:${channelId}:${userId}`;
      const channelMembersKey = `${this.VOICE_PRESENCE_CHANNEL_MEMBERS_PREFIX}:${channelId}:members`;
      const userChannelsKey = `${this.VOICE_PRESENCE_USER_CHANNELS_PREFIX}:${userId}`;

      // Get user info before removing
      const userDataStr = await this.redis.get(userDataKey);
      if (!userDataStr) {
        this.logger.warn(
          `User ${userId} not found in voice channel ${channelId}`,
        );
        // The data may only have expired, with the member still listed
        await this.getChannelPresence(channelId, { gone: userId });
        return;
      }

      const userData = JSON.parse(userDataStr) as VoicePresenceUser;

      if (sid && userData.sid && userData.sid !== sid) {
        this.logger.log(
          `Ignoring stale participant_left for user ${userId} in channel ${channelId}: left session ${sid} is not the current session ${userData.sid}`,
        );
        return;
      }

      // Use pipeline for atomic operations
      const pipeline = this.redis.pipeline();

      // Remove user data
      pipeline.del(userDataKey);

      // Remove user from channel members set
      pipeline.srem(channelMembersKey, userId);

      // Remove channel from user's channels set
      pipeline.srem(userChannelsKey, channelId);

      await pipeline.exec();

      this.announceChannelLeave(channelId, userData);

      this.logger.log(`User ${userId} left voice channel ${channelId}`);
    } catch (error) {
      this.logger.error(
        `Failed to leave voice channel ${channelId} for user ${userId}`,
        error,
      );
      throw error;
    }
  }

  private announceChannelLeave(
    channelId: string,
    user: VoicePresenceUser,
  ): void {
    // Notify other users in the channel
    this.websocketService.sendToRoom(
      channelId,
      ServerEvents.VOICE_CHANNEL_USER_LEFT,
      { channelId, userId: user.id, user: toWireVoiceUser(user) },
    );

    // Fire-and-forget: notify listeners (e.g. the LiveKit module stops this
    // user's replay recording). Uses a domain event so
    // this module does not depend on the LiveKit module.
    this.eventEmitter.emit(VOICE_USER_LEFT, {
      userId: user.id,
      channelId,
    } satisfies VoiceUserLeftEvent);
  }

  /**
   * Of the members whose data expired, those who are really gone, with what is
   * needed to announce it. The one rule for it: nobody LiveKit still has in the
   * room, or can't be asked about, is removed (their next heartbeat restores
   * them), so a LiveKit outage doesn't empty every call.
   */
  private async departedUsers(
    roomId: string,
    expiredUserIds: string[],
    { gone, keep }: ExpiredOptions,
  ): Promise<VoicePresenceUser[]> {
    const departed: VoicePresenceUser[] = [];
    for (const userId of expiredUserIds) {
      if (userId === keep) continue;
      if (
        userId !== gone &&
        (await this.livekitService.isParticipantInRoom(roomId, userId)) !==
          false
      ) {
        continue;
      }
      // Looked up before the removal, so the leave goes out right behind it
      const user = await this.databaseService.user.findUnique({
        where: { id: userId },
        select: PUBLIC_USER_SELECT,
      });
      departed.push({
        id: userId,
        username: user?.username ?? '',
        displayName: user?.displayName ?? undefined,
        avatarUrl: user?.avatarUrl ?? undefined,
        joinedAt: new Date(),
        isDeafened: false,
        isServerMuted: false,
      });
    }
    return departed;
  }

  /**
   * Announce the presence that expired without a leave (a missed webhook, a
   * dead client, a backend restart). Safe on every replica.
   */
  @Cron(CronExpression.EVERY_MINUTE)
  async reconcileExpiredPresence(): Promise<void> {
    let cursor = '0';
    do {
      const [next, keys] = await this.redis.scan(
        cursor,
        'MATCH',
        '*voice_presence:*:members',
        'COUNT',
        500,
      );
      cursor = next;
      for (const key of keys) {
        const [prefix, type, roomId] = key.split(':');
        const members = `${prefix}:${type}`;
        try {
          // Reading a room's presence is what removes the expired from it
          if (members === this.DM_VOICE_PRESENCE_MEMBERS_PREFIX) {
            await this.getDmPresence(roomId);
          } else if (members === this.VOICE_PRESENCE_CHANNEL_MEMBERS_PREFIX) {
            await this.getChannelPresence(roomId);
          }
        } catch {
          // Logged there; the other rooms still get their turn
        }
      }
    } while (cursor !== '0');
  }

  /**
   * Get all users currently in a voice channel
   */
  async getChannelPresence(
    channelId: string,
    options: ExpiredOptions = {},
  ): Promise<VoicePresenceUserDto[]> {
    try {
      const channelMembersKey = `${this.VOICE_PRESENCE_CHANNEL_MEMBERS_PREFIX}:${channelId}:members`;

      // Get all user IDs in the channel (O(1) operation)
      const userIds = await this.redis.smembers(channelMembersKey);

      if (userIds.length === 0) {
        return [];
      }

      // Build keys for user data
      const userDataKeys = userIds.map(
        (userId) =>
          `${this.VOICE_PRESENCE_USER_DATA_PREFIX}:${channelId}:${userId}`,
      );

      // Fetch all user data in one operation (O(m) where m is number of users)
      const values = await this.redis.mget(userDataKeys);

      const users: VoicePresenceUser[] = [];
      const expiredUserIds: string[] = [];

      for (let i = 0; i < values.length; i++) {
        const value = values[i];
        if (value) {
          try {
            const user = JSON.parse(value) as VoicePresenceUser;
            users.push(user);
          } catch (error) {
            this.logger.warn('Failed to parse voice presence data', error);
          }
        } else {
          // User data expired but still in set
          expiredUserIds.push(userIds[i]);
        }
      }

      for (const user of await this.departedUsers(
        channelId,
        expiredUserIds,
        options,
      )) {
        const removed = await this.redis.eval(
          REMOVE_EXPIRED_SCRIPT,
          3,
          `${this.VOICE_PRESENCE_USER_DATA_PREFIX}:${channelId}:${user.id}`,
          channelMembersKey,
          `${this.VOICE_PRESENCE_USER_CHANNELS_PREFIX}:${user.id}`,
          user.id,
          channelId,
        );
        if (removed === 1) {
          this.logger.log(
            `Presence of user ${user.id} in channel ${channelId} expired`,
          );
          this.announceChannelLeave(channelId, user);
        }
      }

      // Sort by join time, then drop internal fields (sid) and normalise
      // joinedAt the same way the socket payload does.
      return users
        .sort(
          (a, b) =>
            new Date(a.joinedAt).getTime() - new Date(b.joinedAt).getTime(),
        )
        .map(toWireVoiceUser);
    } catch (error) {
      this.logger.error(
        `Failed to get presence for voice channel ${channelId}`,
        error,
      );
      throw error;
    }
  }

  /**
   * Channel presence from one caller's point of view: the same users as
   * getChannelPresence, plus `canModerate` — whether the caller may server
   * mute or remove each of them here. REST GET only: socket payloads are
   * shared by every recipient, so they never carry one caller's permissions.
   */
  async getChannelPresenceForViewer(
    channelId: string,
    viewer: { id: string; role: string },
  ): Promise<(VoicePresenceUserDto & { canModerate: boolean })[]> {
    const users = await this.getChannelPresence(channelId);
    const moderatable =
      await this.channelAccessService.moderatableParticipantIds(
        viewer,
        channelId,
        users.map((user) => user.id),
      );
    return users.map((user) => ({
      ...user,
      canModerate: moderatable.has(user.id),
    }));
  }

  /**
   * Refresh a user's presence in the voice channel (extend TTL).
   * If the key has expired (e.g. tab was backgrounded too long),
   * re-register the user so presence is restored on the next heartbeat.
   */
  async refreshPresence(channelId: string, userId: string): Promise<void> {
    try {
      const userDataKey = `${this.VOICE_PRESENCE_USER_DATA_PREFIX}:${channelId}:${userId}`;
      const result = await this.redis.expire(
        userDataKey,
        this.VOICE_PRESENCE_TTL,
      );

      if (result === 0) {
        // A heartbeat can outlive the call (a laptop waking from sleep): no
        // leave would ever come for someone re-registered then. Fails open.
        if (
          (await this.livekitService.isParticipantInRoom(channelId, userId)) ===
          false
        ) {
          await this.getChannelPresence(channelId, { gone: userId });
          return;
        }
        // Key expired or missing — re-register the user
        this.logger.log(
          `Presence expired for user ${userId} in channel ${channelId}, re-registering`,
        );
        await this.handleWebhookChannelParticipantJoined(channelId, userId);
      }
    } catch (error) {
      this.logger.error(
        `Failed to refresh presence for user ${userId} in channel ${channelId}`,
        error,
      );
    }
  }

  /**
   * Refresh a user's presence in a DM voice call (extend TTL).
   * If the key has expired, re-register the user so presence is restored.
   *
   * Errors reach the caller: a non-member is a 403, and a Redis/registration
   * failure must not look like a successful keep-alive (#672).
   */
  async refreshDmPresence(dmGroupId: string, userId: string): Promise<void> {
    try {
      const userDataKey = `${this.DM_VOICE_PRESENCE_USER_DATA_PREFIX}:${dmGroupId}:${userId}`;
      const result = await this.redis.expire(
        userDataKey,
        this.VOICE_PRESENCE_TTL,
      );

      if (result !== 0) {
        // A heartbeat means the call is still alive, so this call's declines
        // are too: they must not expire out from under a long call.
        await this.redis.expire(
          this.dmDeclinesKey(dmGroupId),
          this.VOICE_PRESENCE_TTL,
        );
        return;
      }

      // Key expired or missing — verify membership before re-registering
      await this.assertDmMember(dmGroupId, userId);
      // Registering the first participant rings the other side, so the
      // blocked side of a 1:1 DM can't, and nobody can without actually
      // being in the call (unless LiveKit can't be asked: fail open)
      await assertNotBlockedInDm(this.databaseService, userId, dmGroupId);
      if (
        (await this.livekitService.isParticipantInRoom(dmGroupId, userId)) ===
        false
      ) {
        throw new ConflictException('You are not connected to this call');
      }

      this.logger.log(
        `DM presence expired for user ${userId} in DM ${dmGroupId}, re-registering`,
      );
      await this.handleWebhookDmParticipantJoined(
        dmGroupId,
        userId,
        undefined,
        undefined,
        undefined,
        true,
      );
    } catch (error) {
      // A non-member, a block or no connection is an expected refusal
      if (
        !(error instanceof ForbiddenException) &&
        !(error instanceof ConflictException)
      ) {
        this.logger.error(
          `Failed to refresh DM presence for user ${userId} in DM ${dmGroupId}`,
          error,
        );
      }
      throw error;
    }
  }

  /**
   * Handle participant join from LiveKit webhook
   *
   * This is the authoritative source of truth for voice presence.
   * When LiveKit notifies us a participant joined, we update Redis
   * and emit WebSocket events to all clients.
   */
  async handleWebhookParticipantJoined(
    roomName: string,
    userId: string,
    participantName?: string,
    metadata?: string,
    sid?: string,
  ): Promise<void> {
    try {
      // Determine if this is a channel or DM based on the room name
      // Room names are either channelId (UUID) or dmGroupId (UUID)
      // We need to check if the room is a DM by looking it up

      const dmGroup = await this.databaseService.directMessageGroup.findUnique({
        where: { id: roomName },
      });

      if (dmGroup) {
        // This is a DM voice call
        await this.handleWebhookDmParticipantJoined(
          roomName,
          userId,
          participantName,
          metadata,
          sid,
        );
      } else {
        // This is a channel voice call
        await this.handleWebhookChannelParticipantJoined(
          roomName,
          userId,
          participantName,
          metadata,
          sid,
        );
      }
    } catch (error) {
      this.logger.error(
        `Failed to handle webhook participant_joined for user ${userId} in room ${roomName}`,
        error,
      );
      throw error;
    }
  }

  /**
   * Handle participant leave from LiveKit webhook
   *
   * This is the authoritative source of truth for voice presence.
   * When LiveKit notifies us a participant left, we update Redis
   * and emit WebSocket events to all clients.
   */
  async handleWebhookParticipantLeft(
    roomName: string,
    userId: string,
    sid?: string,
  ): Promise<void> {
    try {
      // Check if this is a DM or channel
      const dmGroup = await this.databaseService.directMessageGroup.findUnique({
        where: { id: roomName },
      });

      if (dmGroup) {
        await this.leaveDmVoice(roomName, userId, sid);
      } else {
        await this.leaveVoiceChannel(roomName, userId, sid);
      }
    } catch (error) {
      this.logger.error(
        `Failed to handle webhook participant_left for user ${userId} in room ${roomName}`,
        error,
      );
      throw error;
    }
  }

  /**
   * Handle channel participant join from webhook
   */
  private async handleWebhookChannelParticipantJoined(
    channelId: string,
    userId: string,
    participantName?: string,
    metadata?: string,
    sid?: string,
  ): Promise<void> {
    // Check if user is already in the channel (duplicate webhook or reconnection)
    const userDataKey = `${this.VOICE_PRESENCE_USER_DATA_PREFIX}:${channelId}:${userId}`;
    const existingData = await this.redis.get(userDataKey);

    if (existingData) {
      // User already in channel - refresh TTL and update the stored session.
      // A different sid means a new LiveKit session for the same identity
      // (rejoin, or another device took over): store it so a lingering
      // participant_left from the old session is recognised as stale. The
      // REST join path also lands here without a sid, and must not clear the
      // sid a webhook already stored.
      const userData = JSON.parse(existingData) as VoicePresenceUser;
      let changed = false;

      if (sid && userData.sid !== sid) {
        this.logger.debug(
          `User ${userId} rejoined channel ${channelId} with new session ${sid}, refreshing presence`,
        );
        userData.sid = sid;
        changed = true;
      } else {
        this.logger.debug(
          `User ${userId} already in channel ${channelId}, refreshing presence`,
        );
      }

      // Update metadata if provided (for isDeafened sync)
      if (metadata) {
        try {
          const parsedMeta = JSON.parse(metadata) as { isDeafened?: boolean };
          if (parsedMeta.isDeafened !== undefined) {
            userData.isDeafened = parsedMeta.isDeafened;
            changed = true;
          }
        } catch {
          // Invalid metadata JSON, ignore
        }
      }

      if (changed) {
        await this.redis.set(
          userDataKey,
          JSON.stringify(userData),
          'EX',
          this.VOICE_PRESENCE_TTL,
        );
      } else {
        await this.redis.expire(userDataKey, this.VOICE_PRESENCE_TTL);
      }
      return;
    }

    // Look up user info from database (only public fields)
    const user = await this.databaseService.user.findUnique({
      where: { id: userId },
      select: PUBLIC_USER_SELECT,
    });

    if (!user) {
      this.logger.warn(
        `User ${userId} not found in database for voice presence`,
      );
      return;
    }

    // Parse metadata for isDeafened
    let isDeafened = false;
    if (metadata) {
      try {
        const parsedMeta = JSON.parse(metadata) as { isDeafened?: boolean };
        isDeafened = parsedMeta.isDeafened ?? false;
      } catch {
        // Invalid metadata JSON, use default
      }
    }

    const isServerMuted = await this.isServerMuted(channelId, userId);

    const voiceUser: VoicePresenceUser = {
      id: user.id,
      username: user.username,
      displayName: user.displayName ?? undefined,
      avatarUrl: user.avatarUrl ?? undefined,
      joinedAt: new Date(),
      isDeafened,
      isServerMuted,
      ...(sid ? { sid } : {}),
    };

    // Keys for Redis SET architecture
    const channelMembersKey = `${this.VOICE_PRESENCE_CHANNEL_MEMBERS_PREFIX}:${channelId}:members`;
    const userChannelsKey = `${this.VOICE_PRESENCE_USER_CHANNELS_PREFIX}:${userId}`;

    // Use pipeline for atomic operations
    const pipeline = this.redis.pipeline();

    // Store user data with TTL
    pipeline.set(
      userDataKey,
      JSON.stringify(voiceUser),
      'EX',
      this.VOICE_PRESENCE_TTL,
    );

    // Add user to channel members set
    pipeline.sadd(channelMembersKey, userId);

    // Add channel to user's channels set
    pipeline.sadd(userChannelsKey, channelId);

    await pipeline.exec();

    // Notify other users in the channel
    this.websocketService.sendToRoom(
      channelId,
      ServerEvents.VOICE_CHANNEL_USER_JOINED,
      {
        channelId,
        user: toWireVoiceUser(voiceUser),
      },
    );

    // The client learns its own server mute from this event (rejoining a
    // channel where a mute still stands)
    if (isServerMuted) {
      this.websocketService.sendToRoom(
        channelId,
        ServerEvents.VOICE_CHANNEL_USER_UPDATED,
        {
          channelId,
          userId,
          user: toWireVoiceUser(voiceUser),
        },
      );
    }

    this.logger.log(
      `[Webhook] User ${userId} joined voice channel ${channelId}`,
    );
  }

  /**
   * Handle DM participant join from webhook
   */
  private async handleWebhookDmParticipantJoined(
    dmGroupId: string,
    userId: string,
    participantName?: string,
    metadata?: string,
    sid?: string,
    restoring = false,
  ): Promise<void> {
    // Check if user is already in the DM call
    const userDataKey = `${this.DM_VOICE_PRESENCE_USER_DATA_PREFIX}:${dmGroupId}:${userId}`;
    const existingData = await this.redis.get(userDataKey);

    if (existingData) {
      // User already in DM call - refresh TTL and store a new session's sid
      // (so a stale participant_left from the old session is ignored). Never
      // clear a stored sid: the REST/refresh path lands here without one.
      const userData = JSON.parse(existingData) as VoicePresenceUser;

      if (sid && userData.sid !== sid) {
        this.logger.debug(
          `User ${userId} rejoined DM ${dmGroupId} with new session ${sid}, refreshing presence`,
        );
        userData.sid = sid;
        await this.redis.set(
          userDataKey,
          JSON.stringify(userData),
          'EX',
          this.VOICE_PRESENCE_TTL,
        );
      } else {
        this.logger.debug(
          `User ${userId} already in DM ${dmGroupId}, refreshing presence`,
        );
        await this.redis.expire(userDataKey, this.VOICE_PRESENCE_TTL);
      }
      return;
    }

    // Look up user info from database (only public fields)
    const user = await this.databaseService.user.findUnique({
      where: { id: userId },
      select: PUBLIC_USER_SELECT,
    });

    if (!user) {
      this.logger.warn(
        `User ${userId} not found in database for DM voice presence`,
      );
      return;
    }

    // Parse metadata for isDeafened
    let isDeafened = false;
    if (metadata) {
      try {
        const parsedMeta = JSON.parse(metadata) as { isDeafened?: boolean };
        isDeafened = parsedMeta.isDeafened ?? false;
      } catch {
        // Invalid metadata JSON, use default
      }
    }

    const voiceUser: VoicePresenceUser = {
      id: user.id,
      username: user.username,
      displayName: user.displayName ?? undefined,
      avatarUrl: user.avatarUrl ?? undefined,
      joinedAt: new Date(),
      isDeafened,
      isServerMuted: false,
      ...(sid ? { sid } : {}),
    };

    // Members whose presence expired must not count, or a call that ended
    // uncleanly stops this one from ringing. A join is a new session, so the
    // user's own leftover goes too; a heartbeat's restore continues it.
    try {
      await this.getDmPresence(
        dmGroupId,
        restoring ? { keep: userId } : { gone: userId },
      );
    } catch {
      // Logged there; the join itself must still register
    }

    // Keys for Redis SET architecture (DM-specific)
    const dmMembersKey = `${this.DM_VOICE_PRESENCE_MEMBERS_PREFIX}:${dmGroupId}:members`;
    const userDmsKey = `${this.DM_VOICE_PRESENCE_USER_DMS_PREFIX}:${userId}`;

    // Store the presence, add the member and read the resulting count in one
    // transaction. Reading the set separately (before the write) let two
    // simultaneous joins both see an empty set and both announce the call.
    const results = await this.redis
      .multi()
      .set(
        userDataKey,
        JSON.stringify(voiceUser),
        'EX',
        this.VOICE_PRESENCE_TTL,
      )
      .sadd(dmMembersKey, userId)
      .sadd(userDmsKey, dmGroupId)
      .scard(dmMembersKey)
      .exec();

    // EXEC answers null when the transaction is discarded, and a per-command
    // error tuple when one write fails: either way nothing is announced.
    const failed = results?.find(([error]) => error);
    if (!results || failed) {
      this.logger.warn(
        `Could not register DM voice presence for ${userId} in ${dmGroupId}`,
        failed?.[0],
      );
      return;
    }

    const addedToCall = results[1]?.[1] === 1;
    const memberCount = results[3]?.[1];
    const isFirstUser = addedToCall && memberCount === 1;

    if (isFirstUser) {
      // A new call: any decline left over from a previous one is void, and
      // it gets its own id (push decline tokens are bound to it)
      const callId = randomUUID();
      // One start for both copies of the ring: the socket event and the push
      // built from the domain event, so a device can recognise its other copy.
      const startedAt = Date.now();
      await this.redis
        .multi()
        .del(this.dmDeclinesKey(dmGroupId))
        .set(
          this.dmCallIdKey(dmGroupId),
          callId,
          'EX',
          this.DM_VOICE_CALL_ID_TTL,
        )
        .set(
          this.dmCallStartKey(dmGroupId),
          `${callId}:${startedAt}`,
          'EX',
          this.DM_VOICE_CALL_START_TTL,
        )
        .exec();

      // First user joining - emit "call started" event
      this.websocketService.sendToRoom(
        RoomName.dmGroup(dmGroupId),
        ServerEvents.DM_VOICE_CALL_STARTED,
        {
          dmGroupId,
          startedBy: userId,
          starter: {
            id: user.id,
            username: user.username,
            displayName: user.displayName,
            avatarUrl: user.avatarUrl,
          },
          startedAt,
        },
      );
      this.eventEmitter.emit(DM_CALL_STARTED, {
        dmGroupId,
        callId,
        startedAt,
        starter: {
          id: user.id,
          username: user.username,
          displayName: user.displayName,
        },
      } satisfies DmCallStartedEvent);
      this.logger.log(
        `[Webhook] User ${userId} started DM voice call in ${dmGroupId}`,
      );
    } else {
      // Not first user - just notify that someone joined
      this.websocketService.sendToRoom(
        RoomName.dmGroup(dmGroupId),
        ServerEvents.DM_VOICE_USER_JOINED,
        {
          dmGroupId,
          user: toWireVoiceUser(voiceUser),
        },
      );
      if (addedToCall) {
        this.eventEmitter.emit(DM_CALL_ANSWERED, {
          dmGroupId,
          userId,
          ...this.callStart(
            await this.redis.mget(this.dmCallStartKeys(dmGroupId)),
          ),
        } satisfies DmCallAnsweredEvent);
      }
      this.logger.log(
        `[Webhook] User ${userId} joined DM voice call ${dmGroupId}`,
      );
    }
  }

  /**
   * Set the caller's deafen state in a DM call: the LiveKit metadata the
   * call's tiles read (a no-op unless they're in the call). DM presence has
   * no per-user update event, so nothing else changes.
   */
  async updateDmDeafenState(
    dmGroupId: string,
    userId: string,
    isDeafened: boolean,
  ): Promise<void> {
    await this.assertDmMember(dmGroupId, userId);
    await this.livekitService.setDeafenMetadata(dmGroupId, userId, isDeafened);
  }

  /**
   * Update a user's deafen state in a voice channel
   * Updates Redis and broadcasts the change to all clients in the channel
   */
  async updateDeafenState(
    channelId: string,
    userId: string,
    isDeafened: boolean,
  ): Promise<void> {
    // What the call's tiles show (only for a participant of the room), also
    // when the presence entry has lapsed
    await this.livekitService.setDeafenMetadata(channelId, userId, isDeafened);

    const userDataKey = `${this.VOICE_PRESENCE_USER_DATA_PREFIX}:${channelId}:${userId}`;
    const userDataStr = await this.redis.get(userDataKey);

    if (!userDataStr) {
      this.logger.warn(
        `User ${userId} not found in voice channel ${channelId} for deafen update`,
      );
      return;
    }

    const userData = JSON.parse(userDataStr) as VoicePresenceUser;
    userData.isDeafened = isDeafened;

    await this.redis.set(
      userDataKey,
      JSON.stringify(userData),
      'EX',
      this.VOICE_PRESENCE_TTL,
    );

    this.websocketService.sendToRoom(
      channelId,
      ServerEvents.VOICE_CHANNEL_USER_UPDATED,
      {
        channelId,
        userId,
        user: toWireVoiceUser(userData),
      },
    );

    this.logger.debug(
      `User ${userId} deafen state updated to ${isDeafened} in channel ${channelId}`,
    );
  }

  /**
   * Update a user's server mute state in a voice channel
   * Updates Redis and broadcasts the change to all clients in the channel
   */
  async updateServerMuteState(
    channelId: string,
    userId: string,
    isServerMuted: boolean,
  ): Promise<void> {
    const userDataKey = `${this.VOICE_PRESENCE_USER_DATA_PREFIX}:${channelId}:${userId}`;
    const userDataStr = await this.redis.get(userDataKey);

    if (!userDataStr) {
      this.logger.warn(
        `User ${userId} not found in voice channel ${channelId} for server mute update`,
      );
      return;
    }

    const userData = JSON.parse(userDataStr) as VoicePresenceUser;
    userData.isServerMuted = isServerMuted;

    await this.redis.set(
      userDataKey,
      JSON.stringify(userData),
      'EX',
      this.VOICE_PRESENCE_TTL,
    );

    this.websocketService.sendToRoom(
      channelId,
      ServerEvents.VOICE_CHANNEL_USER_UPDATED,
      {
        channelId,
        userId,
        user: toWireVoiceUser(userData),
      },
    );

    this.logger.debug(
      `User ${userId} server mute state updated to ${isServerMuted} in channel ${channelId}`,
    );
  }

  /**
   * Get all channels where a user is currently in voice
   */
  async getUserVoiceChannels(userId: string): Promise<string[]> {
    try {
      const userChannelsKey = `${this.VOICE_PRESENCE_USER_CHANNELS_PREFIX}:${userId}`;

      // Get all channel IDs from the user's channels set (O(1) operation)
      const channelIds = await this.redis.smembers(userChannelsKey);

      return channelIds;
    } catch (error) {
      this.logger.error(
        `Failed to get voice channels for user ${userId}`,
        error,
      );
      return [];
    }
  }

  /**
   * Get all DM groups whose voice call the user is currently in
   */
  async getUserDmVoiceCalls(userId: string): Promise<string[]> {
    try {
      return await this.redis.smembers(
        `${this.DM_VOICE_PRESENCE_USER_DMS_PREFIX}:${userId}`,
      );
    } catch (error) {
      this.logger.error(
        `Failed to get DM voice calls for user ${userId}`,
        error,
      );
      return [];
    }
  }

  /**
   * Leave a DM voice call - called by LiveKit webhook handler
   *
   * Like leaveVoiceChannel, a departing sid that differs from the stored one
   * is a stale participant_left from a superseded session and is ignored.
   */
  async leaveDmVoice(
    dmGroupId: string,
    userId: string,
    sid?: string,
  ): Promise<void> {
    try {
      // Keys for Redis SET architecture (DM-specific)
      const userDataKey = `${this.DM_VOICE_PRESENCE_USER_DATA_PREFIX}:${dmGroupId}:${userId}`;
      const dmMembersKey = `${this.DM_VOICE_PRESENCE_MEMBERS_PREFIX}:${dmGroupId}:members`;
      const userDmsKey = `${this.DM_VOICE_PRESENCE_USER_DMS_PREFIX}:${userId}`;

      // Get user info before removing
      const userDataStr = await this.redis.get(userDataKey);
      if (!userDataStr) {
        this.logger.warn(
          `User ${userId} not found in DM voice call ${dmGroupId}`,
        );
        // The data may only have expired, with the member still listed
        await this.getDmPresence(dmGroupId, { gone: userId });
        return;
      }

      const userData = JSON.parse(userDataStr) as VoicePresenceUser;

      if (sid && userData.sid && userData.sid !== sid) {
        this.logger.log(
          `Ignoring stale participant_left for user ${userId} in DM call ${dmGroupId}: left session ${sid} is not the current session ${userData.sid}`,
        );
        return;
      }

      // Remove the presence in one transaction that also counts what is left:
      // the count is what tells the last leave apart from every other one.
      const results = await this.redis
        .multi()
        .del(userDataKey)
        .srem(dmMembersKey, userId)
        .srem(userDmsKey, dmGroupId)
        .scard(dmMembersKey)
        // In the same transaction, so a call started after it can't answer
        .mget(this.dmCallStartKeys(dmGroupId))
        .exec();

      this.announceDmLeave(dmGroupId, userData);

      await this.announceDmCallEndIfEmpty(
        dmGroupId,
        results?.[1]?.[1],
        results?.[3]?.[1],
        results?.[4]?.[1],
      );

      this.logger.log(`User ${userId} left DM voice call ${dmGroupId}`);
    } catch (error) {
      this.logger.error(
        `Failed to leave DM voice call ${dmGroupId} for user ${userId}`,
        error,
      );
      throw error;
    }
  }

  private announceDmLeave(dmGroupId: string, user: VoicePresenceUser): void {
    // Notify other users in the DM call
    this.websocketService.sendToRoom(
      RoomName.dmGroup(dmGroupId),
      ServerEvents.DM_VOICE_USER_LEFT,
      { dmGroupId, userId: user.id, user: toWireVoiceUser(user) },
    );
  }

  /**
   * Decline an incoming DM call.
   *
   * Only a member who is not in the call can decline it, and the decline is
   * remembered for the life of that call (see dmDeclinesKey) so a repeat from
   * another device or a retry is idempotent. Every member of the DM hears it:
   * the decliner's other devices stop ringing and the caller learns of it.
   * Whether that ends the call is the clients' call (a 1:1 decline ends it for
   * the caller); the server never disconnects anyone from LiveKit.
   */
  async declineDmVoiceCall(dmGroupId: string, userId: string): Promise<void> {
    await this.assertDmMember(dmGroupId, userId);

    const users = await this.getDmPresence(dmGroupId);
    if (users.length === 0) {
      throw new ConflictException('There is no active call in this DM group');
    }
    if (users.some((user) => user.id === userId)) {
      throw new ConflictException('You are already in this call');
    }

    const declinesKey = this.dmDeclinesKey(dmGroupId);
    const added = await this.redis.sadd(declinesKey, userId);
    await this.redis.expire(declinesKey, this.VOICE_PRESENCE_TTL);

    // The same person declining again (another tab, a retry) is not news
    if (added === 0) return;

    // The server knows whether this is a 1:1 DM, so clients need not guess
    // from a cache that may be empty. A DM we cannot read counts as a group:
    // a client that is told "group" never ends the call.
    const group = await this.databaseService.directMessageGroup.findUnique({
      where: { id: dmGroupId },
      select: { isGroup: true },
    });

    this.websocketService.sendToRoom(
      RoomName.dmGroup(dmGroupId),
      ServerEvents.DM_VOICE_CALL_DECLINED,
      { dmGroupId, userId, isGroup: group?.isGroup ?? true },
    );
    this.eventEmitter.emit(DM_CALL_DECLINED, {
      dmGroupId,
      userId,
      ...this.callStart(await this.redis.mget(this.dmCallStartKeys(dmGroupId))),
    } satisfies DmCallDeclinedEvent);

    this.logger.log(
      `User ${userId} declined the DM voice call in ${dmGroupId}`,
    );
  }

  /**
   * The id of the DM call that is ringing now, or null when none started in
   * the last DM_VOICE_CALL_ID_TTL seconds.
   */
  async getDmCallId(dmGroupId: string): Promise<string | null> {
    return this.redis.get(this.dmCallIdKey(dmGroupId));
  }

  private dmCallIdKey(dmGroupId: string): string {
    return `${this.DM_VOICE_CALL_ID_PREFIX}:${dmGroupId}`;
  }

  private dmCallStartKey(dmGroupId: string): string {
    return `${this.DM_VOICE_CALL_START_PREFIX}:${dmGroupId}`;
  }

  /** What callStart reads: the call's id and its stored start. */
  private dmCallStartKeys(dmGroupId: string): string[] {
    return [this.dmCallIdKey(dmGroupId), this.dmCallStartKey(dmGroupId)];
  }

  /**
   * The call's start as an event field. Nothing when there is none, or when it
   * was stored for another call than the current id. The id expires long before
   * the start does, so without one the stored start stands.
   */
  private callStart(read: unknown): { startedAt?: number } {
    const [callId, stored] = (read ?? []) as (string | null)[];
    if (!stored) return {};
    const [owner, startedAt] = stored.split(':');
    return callId && callId !== owner ? {} : { startedAt: Number(startedAt) };
  }

  /** Where this call's declines are remembered (a Redis set of user ids). */
  private dmDeclinesKey(dmGroupId: string): string {
    return `${this.DM_VOICE_PRESENCE_DECLINES_PREFIX}:${dmGroupId}`;
  }

  /**
   * Announce that a DM call is over once its last participant is gone, so the
   * devices still ringing stop and this call's declines are forgotten.
   *
   * `removed` and `remaining` come from the same Redis transaction as the
   * removal, so of two simultaneous leaves exactly one sees the empty set and
   * the event goes out once.
   */
  private async announceDmCallEndIfEmpty(
    dmGroupId: string,
    removed: unknown,
    remaining: unknown,
    storedStart: unknown,
  ): Promise<void> {
    if (removed !== 1 || remaining !== 0) return;

    await this.redis.del(
      this.dmDeclinesKey(dmGroupId),
      this.dmCallIdKey(dmGroupId),
      this.dmCallStartKey(dmGroupId),
    );
    this.websocketService.sendToRoom(
      RoomName.dmGroup(dmGroupId),
      ServerEvents.DM_VOICE_CALL_ENDED,
      { dmGroupId },
    );
    this.eventEmitter.emit(DM_CALL_ENDED, {
      dmGroupId,
      ...this.callStart(storedStart),
    } satisfies DmCallEndedEvent);
    this.logger.log(`DM voice call ${dmGroupId} ended`);
  }

  /** Throws unless the user is in the DM group, instance owners included. */
  async assertDmMember(dmGroupId: string, userId: string): Promise<void> {
    const member =
      await this.databaseService.directMessageGroupMember.findFirst({
        where: { groupId: dmGroupId, userId },
        select: { id: true },
      });
    if (!member) {
      throw new ForbiddenException('You are not a member of this DM group');
    }
  }

  /**
   * Get all users currently in a DM voice call
   */
  async getDmPresence(
    dmGroupId: string,
    options: ExpiredOptions = {},
  ): Promise<VoicePresenceUserDto[]> {
    try {
      const dmMembersKey = `${this.DM_VOICE_PRESENCE_MEMBERS_PREFIX}:${dmGroupId}:members`;

      // Get all user IDs in the DM call (O(1) operation)
      const userIds = await this.redis.smembers(dmMembersKey);

      if (userIds.length === 0) {
        return [];
      }

      // Build keys for user data
      const userDataKeys = userIds.map(
        (userId) =>
          `${this.DM_VOICE_PRESENCE_USER_DATA_PREFIX}:${dmGroupId}:${userId}`,
      );

      // Fetch all user data in one operation (O(m) where m is number of users)
      const values = await this.redis.mget(userDataKeys);

      const users: VoicePresenceUser[] = [];
      const unreadUserIds: string[] = [];

      for (let i = 0; i < values.length; i++) {
        const value = values[i];
        if (value) {
          try {
            const user = JSON.parse(value) as VoicePresenceUser;
            users.push(user);
          } catch (error) {
            this.logger.warn('Failed to parse DM voice presence data', error);
          }
        } else {
          // User data expired but still in set
          unreadUserIds.push(userIds[i]);
        }
      }

      const departed = await this.departedUsers(
        dmGroupId,
        unreadUserIds,
        options,
      );
      const expiredUserIds = departed.map((user) => user.id);

      if (expiredUserIds.length > 0) {
        // Drop the expired members and count what is left in one transaction,
        // so reading the presence is also what ends a call whose every
        // participant stopped heartbeating.
        const cleanup = this.redis.multi();
        for (const expiredUserId of expiredUserIds) {
          cleanup.eval(
            REMOVE_EXPIRED_SCRIPT,
            3,
            `${this.DM_VOICE_PRESENCE_USER_DATA_PREFIX}:${dmGroupId}:${expiredUserId}`,
            dmMembersKey,
            `${this.DM_VOICE_PRESENCE_USER_DMS_PREFIX}:${expiredUserId}`,
            expiredUserId,
            dmGroupId,
          );
        }
        cleanup.scard(dmMembersKey);
        cleanup.mget(this.dmCallStartKeys(dmGroupId));
        const results = await cleanup.exec();

        departed.forEach((user, i) => {
          if (results?.[i]?.[1] !== 1) return;
          this.logger.log(
            `Presence of user ${user.id} in DM ${dmGroupId} expired`,
          );
          this.announceDmLeave(dmGroupId, user);
        });

        const removed = results
          ?.slice(0, expiredUserIds.length)
          .some(([, count]) => count === 1)
          ? 1
          : 0;
        await this.announceDmCallEndIfEmpty(
          dmGroupId,
          removed,
          results?.[expiredUserIds.length]?.[1],
          results?.[expiredUserIds.length + 1]?.[1],
        );
      }

      // Sort by join time, then drop internal fields (sid) and normalise
      // joinedAt the same way the socket payload does.
      return users
        .sort(
          (a, b) =>
            new Date(a.joinedAt).getTime() - new Date(b.joinedAt).getTime(),
        )
        .map(toWireVoiceUser);
    } catch (error) {
      this.logger.error(
        `Failed to get presence for DM voice call ${dmGroupId}`,
        error,
      );
      throw error;
    }
  }
}
