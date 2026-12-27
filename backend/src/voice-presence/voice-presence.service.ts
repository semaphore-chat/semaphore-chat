import type { VoicePresenceUser as VoicePresenceUserDto } from '@semaphore-chat/shared';
import {
  BadRequestException,
  ConflictException,
  ForbiddenException,
  Injectable,
  Logger,
  Inject,
  ServiceUnavailableException,
} from '@nestjs/common';
import { ChannelType } from '@prisma/client';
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
  VOICE_USER_JOINED,
  VOICE_USER_LEFT,
  VoiceUserJoinedEvent,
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
import { OnEvent } from '@nestjs/event-emitter';
import {
  REPLAY_VOICE_SETTING_CHANGED,
  ReplayVoiceSettingChangedEvent,
} from '@/common/events/replay-voice.events';
import {
  FORGET_LEFT_RECORDING_SCRIPT,
  ReplayFlags,
  replayFlagsOf,
  ReplayState,
  ReplayVoiceMarks,
} from './replay-voice-marks';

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
  /**
   * DM calls: restored by a heartbeat that couldn't ask LiveKit whether this is
   * still the session it was. The webhook of a new session settles it.
   */
  unsure?: boolean;
}

/** Which kind of call a room id names. */
type CallKind = 'channel' | 'dm';

/**
 * Take an expired presence out of its sets, unless the user has rejoined since
 * it was read (their data key is back). Of two replicas only one is told 1.
 * The recording mark stays unless it is the leaving session's.
 *
 * KEYS: user data, room members, user's rooms, replay recording, notice, told
 * ARGV: userId, roomId, the leaving session id ('' when unknown)
 */
const REMOVE_EXPIRED_SCRIPT = `
if redis.call('EXISTS', KEYS[1]) == 1 then return 0 end
redis.call('SREM', KEYS[3], ARGV[2])
local mark = redis.call('GET', KEYS[4])
if mark and mark ~= '' and mark == ARGV[3] then redis.call('DEL', KEYS[4]) end
redis.call('DEL', KEYS[5], KEYS[6])
return redis.call('SREM', KEYS[2], ARGV[1])
`;

/**
 * Take a user out of a DM call, and when they were the last, end it: its id,
 * start and declines go in the same step, so a call that starts right after
 * keeps its own. Only while their data is what the caller read (ARGV 3, '' for
 * expired), so a session that began since stays. A rejoin keeps the replay
 * keys; a leave takes only the leaving session's recording mark.
 *
 * KEYS: user data, call members, user's DMs, call id, call start, declines,
 * replay recording, notice, told
 * ARGV: userId, dmGroupId, the data read, '1' when rejoining, the leaving
 * session id ('' when unknown)
 * Returns: removed, ended, the ended call's id, its start
 */
const REMOVE_FROM_DM_SCRIPT = `
if (redis.call('GET', KEYS[1]) or '') ~= ARGV[3] then return {0, 0} end
local present = redis.call('DEL', KEYS[1])
local listed = redis.call('SREM', KEYS[2], ARGV[1])
redis.call('SREM', KEYS[3], ARGV[2])
if ARGV[4] ~= '1' then
  local mark = redis.call('GET', KEYS[7])
  if mark and mark ~= '' and mark == ARGV[5] then redis.call('DEL', KEYS[7]) end
  redis.call('DEL', KEYS[8], KEYS[9])
end
if listed == 0 or redis.call('SCARD', KEYS[2]) > 0 then
  return {math.max(present, listed), 0}
end
local call = redis.call('MGET', KEYS[4], KEYS[5])
redis.call('DEL', KEYS[4], KEYS[5], KEYS[6])
return {1, 1, call[1], call[2]}
`;

/**
 * What a DM registration knows of the user's LiveKit session:
 * - `new`: it began since they were last seen (a join). Rings when they're alone.
 * - `running`: a heartbeat of a session that was there before. Never rings.
 * - `unsure`: a heartbeat that couldn't ask LiveKit. Doesn't ring; the webhook
 *   of a new session still can.
 */
type DmSession = 'new' | 'running' | 'unsure';

/** A DM call that ended, with its start when still known. */
type EndedDmCall = Omit<DmCallEndedEvent, 'dmGroupId'>;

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

/** The waits before telling a call about a changed setting again. */
const ANNOUNCE_RETRY_DELAYS_MS = [100, 500];

@Injectable()
export class VoicePresenceService {
  private readonly logger = new Logger(VoicePresenceService.name);
  private readonly marks: ReplayVoiceMarks;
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
  /**
   * A LiveKit session younger than this can't be the one whose presence
   * expired. Below the TTL, to leave room for LiveKit's clock being off.
   */
  private readonly NEW_SESSION_MAX_AGE_MS = 60_000;
  private reconciling = false;
  // A moderator's server mute, per channel and user: it outlives the call
  private readonly VOICE_SERVER_MUTE_PREFIX = 'voice_server_mute';
  private readonly VOICE_SERVER_MUTE_TTL = 30 * 24 * 60 * 60; // 30 days
  // Marks a channel a user left, so an entrance sound stays silent while apps
  // rejoin, up to 5 minutes after leaving
  private readonly VOICE_PRESENCE_LEFT_PREFIX = 'voice_presence:left';
  private readonly VOICE_PRESENCE_LEFT_TTL = 330;

  constructor(
    @Inject(REDIS_CLIENT) private readonly redis: Redis,
    private readonly websocketService: WebsocketService,
    private readonly databaseService: DatabaseService,
    private readonly eventEmitter: EventEmitter2,
    private readonly channelAccessService: ChannelAccessService,
    private readonly livekitService: LivekitService,
  ) {
    this.marks = new ReplayVoiceMarks(redis, databaseService, this.logger);
  }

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

  private async toWireUsers(
    roomId: string,
    users: VoicePresenceUser[],
  ): Promise<VoicePresenceUserDto[]> {
    const states = await this.marks.read(
      roomId,
      users.map((user) => user.id),
    );
    return users.map((user, i) => this.toWireWithReplay(user, states[i]));
  }

  private toWireWithReplay(
    user: VoicePresenceUser,
    state: ReplayState,
  ): VoicePresenceUserDto & ReplayFlags {
    return { ...toWireVoiceUser(user), ...replayFlagsOf(state, user) };
  }

  private async readReplayState(
    roomId: string,
    userId: string,
  ): Promise<ReplayState> {
    const [state] = await this.marks.read(roomId, [userId]);
    return state;
  }

  private sendUpdated(
    kind: CallKind,
    roomId: string,
    user: VoicePresenceUserDto,
  ): boolean {
    return kind === 'channel'
      ? this.websocketService.sendToRoom(
          roomId,
          ServerEvents.VOICE_CHANNEL_USER_UPDATED,
          { channelId: roomId, userId: user.id, user },
        )
      : this.websocketService.sendToRoom(
          RoomName.dmGroup(roomId),
          ServerEvents.DM_VOICE_USER_UPDATED,
          { dmGroupId: roomId, userId: user.id, user },
        );
  }

  /** The stored presence entry of one user of a call. */
  private async storedUser(
    kind: CallKind,
    roomId: string,
    userId: string,
  ): Promise<VoicePresenceUser | null> {
    const prefix =
      kind === 'channel'
        ? this.VOICE_PRESENCE_USER_DATA_PREFIX
        : this.DM_VOICE_PRESENCE_USER_DATA_PREFIX;
    const data = await this.redis.get(`${prefix}:${roomId}:${userId}`);
    return data ? (JSON.parse(data) as VoicePresenceUser) : null;
  }

  /**
   * Who a call lists: the stored entry, or, for a member whose entry has
   * lapsed, one made from the database. Null when the call doesn't have them.
   */
  private async listedUser(
    kind: CallKind,
    roomId: string,
    userId: string,
  ): Promise<VoicePresenceUser | null> {
    const stored = await this.storedUser(kind, roomId, userId);
    if (stored) return stored;
    const prefix =
      kind === 'channel'
        ? this.VOICE_PRESENCE_CHANNEL_MEMBERS_PREFIX
        : this.DM_VOICE_PRESENCE_MEMBERS_PREFIX;
    const listed = await this.redis.sismember(
      `${prefix}:${roomId}:members`,
      userId,
    );
    if (listed !== 1) return null;
    return {
      ...(await this.bareUser(userId)),
      isServerMuted:
        kind === 'channel' && (await this.isServerMuted(roomId, userId)),
    };
  }

  /** A presence user for someone whose entry is gone. */
  private async bareUser(userId: string): Promise<VoicePresenceUser> {
    const user = await this.databaseService.user.findUnique({
      where: { id: userId },
      select: PUBLIC_USER_SELECT,
    });
    return {
      id: userId,
      username: user?.username ?? '',
      displayName: user?.displayName ?? undefined,
      avatarUrl: user?.avatarUrl ?? undefined,
      joinedAt: new Date(),
      isDeafened: false,
      isServerMuted: false,
    };
  }

  /**
   * Send a call the current state of one of its users. The marks are read
   * first and the user after them, so nothing waits between reading the user
   * and sending: events keep the order of the changes. False when the call
   * doesn't list them. With `strict`, throws unless the call was really told.
   */
  private async tellUpdated(
    kind: CallKind,
    roomId: string,
    userId: string,
    { strict = false, mustRecord = false } = {},
  ): Promise<boolean> {
    const state = await this.readReplayState(roomId, userId);
    if (strict && !state.complete) {
      throw new ServiceUnavailableException('Could not tell the call');
    }
    const user = await this.listedUser(kind, roomId, userId);
    if (!user) return false;
    // The mark this request set is gone again: a "not recording" must not
    // count as the notice
    if (mustRecord && !state.recording) {
      throw new ServiceUnavailableException('Could not tell the call');
    }
    const wireUser = this.toWireWithReplay(user, state);
    if (!this.sendUpdated(kind, roomId, wireUser) && strict) {
      throw new ServiceUnavailableException('Could not tell the call');
    }
    await this.confirmSent(
      kind,
      roomId,
      userId,
      state.complete ? wireUser : null,
    );
    return true;
  }

  /**
   * After an event went out: note what it said, then read again and send a
   * correction if the replay fields changed meanwhile. A change is sent by
   * whoever made it only after it is stored, so this way an older value never
   * arrives last, whichever backend copy sends it. `sent` is null when the
   * event's fields were guesses. Never throws: the event is already out.
   */
  private async confirmSent(
    kind: CallKind,
    roomId: string,
    userId: string,
    sent: ReplayFlags | null,
  ): Promise<void> {
    try {
      if (sent) await this.marks.setTold(roomId, userId, sent);
      const state = await this.readReplayState(roomId, userId);
      if (!state.complete) return;
      const user = await this.storedUser(kind, roomId, userId);
      if (!user) return;
      const now = this.toWireWithReplay(user, state);
      if (
        sent &&
        sent.voiceInReplays === now.voiceInReplays &&
        sent.recordsVoices === now.recordsVoices
      ) {
        return;
      }
      if (this.sendUpdated(kind, roomId, now)) {
        await this.marks.setTold(roomId, userId, now);
      }
    } catch (error) {
      this.logger.error(
        `Could not check what room ${roomId} was told about ${userId}`,
        error,
      );
    }
  }

  /** Best effort: the heartbeat sends what this could not. */
  private async tryTellUpdated(
    kind: CallKind,
    roomId: string,
    userId: string,
  ): Promise<void> {
    try {
      await this.tellUpdated(kind, roomId, userId);
    } catch (error) {
      this.logger.error(`Could not update ${userId} in room ${roomId}`, error);
    }
  }

  /** On a heartbeat: tell the call what it was not told. */
  private async repairReplayState(
    kind: CallKind,
    roomId: string,
    userId: string,
  ): Promise<void> {
    try {
      const state = await this.readReplayState(roomId, userId);
      const user = await this.storedUser(kind, roomId, userId);
      if (!state.complete || !user) return;
      const flags = replayFlagsOf(state, user);
      if (await this.marks.wasTold(roomId, userId, flags)) return;
      await this.tellUpdated(kind, roomId, userId, { strict: true });
    } catch (error) {
      this.logger.error(
        `Could not repair the replay state of ${userId} in room ${roomId}`,
        error,
      );
    }
  }

  private async retry<T>(action: () => Promise<T>): Promise<T> {
    for (const delay of ANNOUNCE_RETRY_DELAYS_MS) {
      try {
        return await action();
      } catch (error) {
        this.logger.warn(`Retrying in ${delay} ms`, error);
        await new Promise((resolve) => setTimeout(resolve, delay));
      }
    }
    return action();
  }

  /**
   * The notice: the user's app starts or stops keeping voices for a replay.
   * Succeeds only when the call was told. Starting is refused unless they are
   * in the call.
   */
  async setRecordsVoices(
    kind: CallKind,
    roomId: string,
    userId: string,
    recording: boolean,
  ): Promise<void> {
    if (!recording) {
      await this.marks.stopRecording(roomId, userId);
    } else {
      const user = await this.storedUser(kind, roomId, userId);
      const sessions = user
        ? await this.livekitService.roomSessions(roomId)
        : null;
      if (!user || (sessions && !sessions.has(userId))) {
        throw new ConflictException('You are not connected to this call');
      }
      // No session when LiveKit can't be asked: the stored one may be the
      // session before a reconnect
      await this.marks.startRecording(
        roomId,
        userId,
        sessions?.get(userId)?.sid,
      );
    }
    await this.tellUpdated(kind, roomId, userId, {
      strict: true,
      mustRecord: recording,
    });
  }

  /** "Keep my voice out of replays" changed: tell every call they are in. */
  @OnEvent(REPLAY_VOICE_SETTING_CHANGED)
  async onReplayVoiceSettingChanged({
    userId,
  }: ReplayVoiceSettingChangedEvent): Promise<void> {
    const lists: [CallKind, string][] = [
      ['channel', this.VOICE_PRESENCE_USER_CHANNELS_PREFIX],
      ['dm', this.DM_VOICE_PRESENCE_USER_DMS_PREFIX],
    ];
    for (const [kind, prefix] of lists) {
      try {
        // Not getUserVoiceChannels, which answers [] when Redis fails
        const roomIds = await this.retry(() =>
          this.redis.smembers(`${prefix}:${userId}`),
        );
        for (const roomId of roomIds) {
          try {
            await this.retry(() =>
              this.tellUpdated(kind, roomId, userId, { strict: true }),
            );
          } catch (error) {
            this.logger.error(
              `Could not tell room ${roomId} about the replay voice setting of ${userId}`,
              error,
            );
          }
        }
      } catch (error) {
        this.logger.error(
          `Could not list the calls of ${userId} for their replay voice setting`,
          error,
        );
      }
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

  /** Whether the user left this channel within the leave mark's lifetime. */
  async recentlyLeft(channelId: string, userId: string): Promise<boolean> {
    return (
      (await this.redis.get(
        `${this.VOICE_PRESENCE_LEFT_PREFIX}:${channelId}:${userId}`,
      )) === '1'
    );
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
    const channel = await this.databaseService.channel.findUnique({
      where: { id: channelId },
      select: { type: true },
    });
    if (channel?.type !== ChannelType.VOICE) {
      throw new BadRequestException('Not a voice channel');
    }
    // Only someone in the call is listed; the webhook lists them if LiveKit
    // does not know them yet. Fails open when it can't be asked.
    const sessions = await this.livekitService.roomSessions(channelId);
    if (sessions && !sessions.has(userId)) return;

    // Delegate to the same logic used by the webhook handler
    await this.handleWebhookChannelParticipantJoined(
      channelId,
      userId,
      undefined,
      undefined,
      sessions ? !!sessions.get(userId)?.replayNotice : undefined,
      sessions?.get(userId)?.sid,
      sessions !== null,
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

      const userDataStr = await this.departingData(
        userDataKey,
        channelMembersKey,
        channelId,
        userId,
        sid,
      );
      if (userDataStr === undefined) return;
      if (userDataStr === null) {
        // The data may only have expired, with the member still listed
        await this.removeExpiredFromChannel(channelId, userId, sid);
        return;
      }

      const userData = JSON.parse(userDataStr) as VoicePresenceUser;

      // Use pipeline for atomic operations
      const pipeline = this.redis.pipeline();

      // Remove user data
      pipeline.del(userDataKey);

      // Remove user from channel members set
      pipeline.srem(channelMembersKey, userId);

      // Remove channel from user's channels set
      pipeline.srem(userChannelsKey, channelId);
      pipeline.set(
        `${this.VOICE_PRESENCE_LEFT_PREFIX}:${channelId}:${userId}`,
        '1',
        'EX',
        this.VOICE_PRESENCE_LEFT_TTL,
      );
      pipeline.del(
        this.marks.noticeKey(channelId, userId),
        this.marks.toldKey(channelId, userId),
      );
      pipeline.eval(
        FORGET_LEFT_RECORDING_SCRIPT,
        1,
        this.marks.recordingKey(channelId, userId),
        sid ?? userData.sid ?? '',
      );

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
   * The stored presence a leave is about: null when it expired or never was,
   * undefined when the leave must be ignored because the user is still there in
   * another session. Without a stored sid to compare the departing one with,
   * LiveKit is asked; while it can't answer they stay, and the reconcile
   * removes them.
   */
  private async departingData(
    userDataKey: string,
    membersKey: string,
    roomId: string,
    userId: string,
    sid?: string,
  ): Promise<string | null | undefined> {
    const sidOf = (data: string | null) =>
      data ? (JSON.parse(data) as VoicePresenceUser).sid : undefined;

    let data = await this.redis.get(userDataKey);
    if (!sid) return data;
    if (!sidOf(data)) {
      // Already gone altogether (a REST leave came first)
      if (!data && (await this.redis.sismember(membersKey, userId)) === 0) {
        return undefined;
      }
      const sessions = await this.livekitService.roomSessions(roomId);
      const current = sessions?.get(userId);
      if (!sessions || (current && current.sid !== sid)) {
        this.logger.log(
          `Ignoring participant_left of session ${sid}: user ${userId} may still be in room ${roomId}`,
        );
        return undefined;
      }
      data = await this.redis.get(userDataKey);
    }
    const storedSid = sidOf(data);
    if (storedSid && storedSid !== sid) {
      this.logger.log(
        `Ignoring stale participant_left for user ${userId} in room ${roomId}: left session ${sid} is not the current session ${storedSid}`,
      );
      return undefined;
    }
    return data;
  }

  /** The members of a room: those with live data, and the ids without. */
  private async readMembers(
    membersKey: string,
    userDataPrefix: string,
  ): Promise<{ users: VoicePresenceUser[]; expired: string[] }> {
    const users: VoicePresenceUser[] = [];
    const expired: string[] = [];
    const userIds = await this.redis.smembers(membersKey);
    if (userIds.length === 0) return { users, expired };

    const values = await this.redis.mget(
      userIds.map((userId) => `${userDataPrefix}:${userId}`),
    );
    values.forEach((value, i) => {
      if (!value) {
        expired.push(userIds[i]);
        return;
      }
      try {
        users.push(JSON.parse(value) as VoicePresenceUser);
      } catch (error) {
        this.logger.warn('Failed to parse voice presence data', error);
      }
    });
    return { users, expired };
  }

  /**
   * Of the members whose data expired, those who are really gone, with what is
   * needed to announce it: `gone`, whom the caller knows about, and everyone
   * LiveKit says is not in the room. While LiveKit can't be asked the others
   * stay, so an outage doesn't empty every call.
   */
  private async departedUsers(
    roomId: string,
    expired: string[],
    gone?: string,
  ): Promise<VoicePresenceUser[]> {
    let departed = expired;
    if (expired.some((userId) => userId !== gone)) {
      const sessions = await this.livekitService.roomSessions(roomId);
      departed = expired.filter(
        (userId) => userId === gone || sessions?.has(userId) === false,
      );
    }
    // Looked up before the removal, so the leave goes out right behind it
    return Promise.all(departed.map((userId) => this.bareUser(userId)));
  }

  /** Remove and announce the channel members who expired and are gone. */
  private async removeExpiredFromChannel(
    channelId: string,
    gone?: string,
    goneSid?: string,
  ): Promise<void> {
    const membersKey = `${this.VOICE_PRESENCE_CHANNEL_MEMBERS_PREFIX}:${channelId}:members`;
    const dataPrefix = `${this.VOICE_PRESENCE_USER_DATA_PREFIX}:${channelId}`;
    const { expired } = await this.readMembers(membersKey, dataPrefix);

    for (const user of await this.departedUsers(channelId, expired, gone)) {
      await this.redis.set(
        `${this.VOICE_PRESENCE_LEFT_PREFIX}:${channelId}:${user.id}`,
        '1',
        'EX',
        this.VOICE_PRESENCE_LEFT_TTL,
      );
      const removed = await this.redis.eval(
        REMOVE_EXPIRED_SCRIPT,
        6,
        `${dataPrefix}:${user.id}`,
        membersKey,
        `${this.VOICE_PRESENCE_USER_CHANNELS_PREFIX}:${user.id}`,
        this.marks.recordingKey(channelId, user.id),
        this.marks.noticeKey(channelId, user.id),
        this.marks.toldKey(channelId, user.id),
        user.id,
        channelId,
        (user.id === gone && goneSid) || '',
      );
      if (removed !== 1) continue;
      this.logger.log(
        `Presence of user ${user.id} in channel ${channelId} expired`,
      );
      this.announceChannelLeave(channelId, user);
    }
  }

  /**
   * Remove and announce the DM call members who expired and are gone. When that
   * ends the call, the caller gets it back and must emit DM_CALL_ENDED.
   */
  private async removeExpiredFromDm(
    dmGroupId: string,
    gone?: string,
    rejoining = false,
    goneSid?: string,
  ): Promise<EndedDmCall | undefined> {
    const { expired } = await this.readMembers(
      `${this.DM_VOICE_PRESENCE_MEMBERS_PREFIX}:${dmGroupId}:members`,
      `${this.DM_VOICE_PRESENCE_USER_DATA_PREFIX}:${dmGroupId}`,
    );
    let ended: EndedDmCall | undefined;
    for (const user of await this.departedUsers(dmGroupId, expired, gone)) {
      ended =
        (await this.removeFromDm(
          dmGroupId,
          user,
          '',
          rejoining && user.id === gone,
          (user.id === gone && goneSid) || '',
        )) ?? ended;
    }
    return ended;
  }

  /**
   * Announce the presence that expired without a leave (a missed webhook, a
   * dead client, a backend restart). Safe on every replica.
   */
  @Cron(CronExpression.EVERY_MINUTE)
  async reconcileExpiredPresence(): Promise<void> {
    // A slow LiveKit can make one scan outlast the minute
    if (this.reconciling) return;
    this.reconciling = true;
    try {
      await this.scanExpiredPresence();
    } finally {
      this.reconciling = false;
    }
  }

  private async scanExpiredPresence(): Promise<void> {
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
          if (members === this.DM_VOICE_PRESENCE_MEMBERS_PREFIX) {
            const ended = await this.removeExpiredFromDm(roomId);
            if (ended) this.emitDmCallEnded(roomId, ended);
          } else if (members === this.VOICE_PRESENCE_CHANNEL_MEMBERS_PREFIX) {
            await this.removeExpiredFromChannel(roomId);
          }
        } catch (error) {
          // The other rooms still get their turn
          this.logger.error(
            `Failed to remove expired presence from room ${roomId}`,
            error,
          );
        }
      }
    } while (cursor !== '0');
  }

  /**
   * Get all users currently in a voice channel. Expired members are left out
   * here and removed by the reconcile, so a read never waits for LiveKit.
   */
  async getChannelPresence(channelId: string): Promise<VoicePresenceUserDto[]> {
    try {
      const { users } = await this.readMembers(
        `${this.VOICE_PRESENCE_CHANNEL_MEMBERS_PREFIX}:${channelId}:members`,
        `${this.VOICE_PRESENCE_USER_DATA_PREFIX}:${channelId}`,
      );

      // Sort by join time, then drop internal fields (sid) and normalise
      // joinedAt the same way the socket payload does.
      users.sort(
        (a, b) =>
          new Date(a.joinedAt).getTime() - new Date(b.joinedAt).getTime(),
      );
      return await this.toWireUsers(channelId, users);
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
      await this.marks.refresh(channelId, userId);

      if (result !== 0) {
        await this.repairReplayState('channel', channelId, userId);
      } else {
        // A heartbeat can outlive the call (a laptop waking from sleep): no
        // leave would ever come for someone re-registered then. Fails open.
        const sessions = await this.livekitService.roomSessions(channelId);
        if (sessions && !sessions.has(userId)) {
          await this.removeExpiredFromChannel(channelId, userId);
          return;
        }
        // Key expired or missing — re-register the user
        this.logger.log(
          `Presence expired for user ${userId} in channel ${channelId}, re-registering`,
        );
        const session = sessions?.get(userId);
        const isJoin =
          !!session &&
          Date.now() - session.joinedAt < this.NEW_SESSION_MAX_AGE_MS;
        await this.handleWebhookChannelParticipantJoined(
          channelId,
          userId,
          undefined,
          session?.sid,
          sessions ? !!session?.replayNotice : undefined,
          session?.sid,
          isJoin,
        );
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
      await this.marks.refresh(dmGroupId, userId);

      if (result !== 0) {
        // A heartbeat means the call is still alive, so this call's declines
        // are too: they must not expire out from under a long call.
        await this.redis.expire(
          this.dmDeclinesKey(dmGroupId),
          this.VOICE_PRESENCE_TTL,
        );
        await this.repairReplayState('dm', dmGroupId, userId);
        return;
      }

      // Key expired or missing — verify membership before re-registering
      await this.assertDmMember(dmGroupId, userId);
      // Registering the first participant rings the other side, so the
      // blocked side of a 1:1 DM can't, and nobody can without actually
      // being in the call (unless LiveKit can't be asked: fail open)
      await assertNotBlockedInDm(this.databaseService, userId, dmGroupId);
      const sessions = await this.livekitService.roomSessions(dmGroupId);
      const session = sessions?.get(userId);
      if (sessions && !session) {
        throw new ConflictException('You are not connected to this call');
      }

      // Clients heartbeat right after connecting, so this may be a new call
      // whose webhook is still on its way: the session's age tells
      let kind: DmSession;
      if (session) {
        kind =
          Date.now() - session.joinedAt < this.NEW_SESSION_MAX_AGE_MS
            ? 'new'
            : 'running';
      } else {
        const listed = await this.redis.sismember(
          `${this.DM_VOICE_PRESENCE_MEMBERS_PREFIX}:${dmGroupId}:members`,
          userId,
        );
        kind = listed === 1 ? 'unsure' : 'new';
      }

      this.logger.log(
        `DM presence expired for user ${userId} in DM ${dmGroupId}, re-registering`,
      );
      await this.handleWebhookDmParticipantJoined(
        dmGroupId,
        userId,
        undefined,
        session?.sid,
        { kind, heartbeat: true },
        session ? !!session.replayNotice : undefined,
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
    metadata?: string,
    sid?: string,
    replayNotice?: boolean,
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
          metadata,
          sid,
          undefined,
          replayNotice,
        );
      } else {
        // This is a channel voice call
        await this.handleWebhookChannelParticipantJoined(
          roomName,
          userId,
          metadata,
          sid,
          replayNotice,
          sid,
          true,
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
    metadata?: string,
    sid?: string,
    replayNotice?: boolean,
    noticeSid = sid,
    isJoin = false,
  ): Promise<void> {
    const forgotRecording = await this.marks.forgetOldRecording(
      channelId,
      userId,
      sid,
    );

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
      const before = await this.readReplayState(channelId, userId);
      const flagsBefore = replayFlagsOf(before, userData);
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
      await this.marks.setNotice(channelId, userId, replayNotice, noticeSid);
      const flags = replayFlagsOf(
        await this.readReplayState(channelId, userId),
        userData,
      );
      if (
        forgotRecording ||
        flags.voiceInReplays !== flagsBefore.voiceInReplays
      ) {
        await this.tryTellUpdated('channel', channelId, userId);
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
    // Read before the write, so nothing waits between it and the event
    await this.marks.setNotice(channelId, userId, replayNotice, noticeSid);
    const state = await this.readReplayState(channelId, userId);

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

    const results = await pipeline.exec();
    const newlyListed = results?.[1]?.[1] === 1;
    // Still listed though the entry had lapsed: clients that list them ignore
    // "joined", so they also get "updated"
    const wasListed = results?.[1]?.[1] === 0;

    // Notify other users in the channel
    const wireUser = this.toWireWithReplay(voiceUser, state);
    this.websocketService.sendToRoom(
      channelId,
      ServerEvents.VOICE_CHANNEL_USER_JOINED,
      { channelId, user: wireUser },
    );
    // The client learns its own server mute from this event (rejoining a
    // channel where a mute still stands)
    if (isServerMuted || wasListed) {
      this.sendUpdated('channel', channelId, wireUser);
    }
    await this.confirmSent(
      'channel',
      channelId,
      userId,
      state.complete ? wireUser : null,
    );

    this.logger.log(
      `[Webhook] User ${userId} joined voice channel ${channelId}`,
    );
    if (newlyListed && isJoin) {
      this.eventEmitter.emit(VOICE_USER_JOINED, {
        userId,
        channelId,
      } satisfies VoiceUserJoinedEvent);
    }
  }

  /**
   * Handle DM participant join from webhook
   */
  private async handleWebhookDmParticipantJoined(
    dmGroupId: string,
    userId: string,
    metadata?: string,
    sid?: string,
    { kind, heartbeat }: { kind: DmSession; heartbeat: boolean } = {
      kind: 'new',
      heartbeat: false,
    },
    replayNotice?: boolean,
  ): Promise<void> {
    const forgotRecording = await this.marks.forgetOldRecording(
      dmGroupId,
      userId,
      sid,
    );

    // Check if user is already in the DM call
    const userDataKey = `${this.DM_VOICE_PRESENCE_USER_DATA_PREFIX}:${dmGroupId}:${userId}`;
    const existingData = await this.redis.get(userDataKey);

    const userData = existingData
      ? (JSON.parse(existingData) as VoicePresenceUser)
      : null;
    // A heartbeat just got here first but couldn't tell: this webhook can. Much
    // later it is a reconnect.
    const settles =
      !!userData?.unsure &&
      !!sid &&
      Date.now() - new Date(userData.joinedAt).getTime() <
        this.NEW_SESSION_MAX_AGE_MS;

    if (userData && !settles) {
      // User already in DM call - refresh TTL and store a new session's sid
      // (so a stale participant_left from the old session is ignored). Never
      // clear a stored sid: the REST/refresh path lands here without one.
      const newSession = !!sid && userData.sid !== sid;
      const flagsBefore = replayFlagsOf(
        await this.readReplayState(dmGroupId, userId),
        userData,
      );
      if (newSession) {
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
      await this.marks.setNotice(dmGroupId, userId, replayNotice, sid);
      const flags = replayFlagsOf(
        await this.readReplayState(dmGroupId, userId),
        userData,
      );
      if (
        forgotRecording ||
        flags.voiceInReplays !== flagsBefore.voiceInReplays
      ) {
        await this.tryTellUpdated('dm', dmGroupId, userId);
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
      ...(kind === 'unsure' ? { unsure: true } : {}),
    };

    // Members whose presence expired must not count, or a call that ended
    // uncleanly stops this one from ringing. A new session takes the user's own
    // leftover out too; a heartbeat of a running one continues it.
    let replaced: EndedDmCall | undefined;
    if (kind === 'new') {
      try {
        if (userData && existingData) {
          replaced = await this.removeFromDm(
            dmGroupId,
            userData,
            existingData,
            true,
          );
        }
        replaced =
          (await this.removeExpiredFromDm(dmGroupId, userId, true)) ?? replaced;
      } catch (error) {
        // The join itself must still register
        this.logger.error(
          `Failed to remove expired presence from DM ${dmGroupId}`,
          error,
        );
      }
    }

    // Read before the write, so that a leave can't get in between the write
    // and the event. A rejoin's removal above keeps the replay keys.
    await this.marks.setNotice(dmGroupId, userId, replayNotice, sid);
    const state = await this.readReplayState(dmGroupId, userId);

    // Keys for Redis SET architecture (DM-specific)
    const dmMembersKey = `${this.DM_VOICE_PRESENCE_MEMBERS_PREFIX}:${dmGroupId}:members`;
    const userDmsKey = `${this.DM_VOICE_PRESENCE_USER_DMS_PREFIX}:${userId}`;

    // Store the presence, add the member and read the resulting count in one
    // transaction. Reading the set separately (before the write) let two
    // simultaneous joins both see an empty set and both announce the call.
    const transaction = this.redis.multi();
    const data = JSON.stringify(voiceUser);
    if (heartbeat) {
      // A webhook that got in since knows the session better
      transaction.set(userDataKey, data, 'EX', this.VOICE_PRESENCE_TTL, 'NX');
    } else {
      transaction.set(userDataKey, data, 'EX', this.VOICE_PRESENCE_TTL);
    }
    const results = await transaction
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
      if (replaced) this.emitDmCallEnded(dmGroupId, replaced);
      return;
    }

    const addedToCall = results[1]?.[1] === 1;
    const memberCount = results[3]?.[1];
    const isFirstUser = kind === 'new' && addedToCall && memberCount === 1;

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
        ...(replaced ? { replaced } : {}),
      } satisfies DmCallStartedEvent);
      this.logger.log(
        `[Webhook] User ${userId} started DM voice call in ${dmGroupId}`,
      );
    } else {
      // Not first user - just notify that someone joined
      const wireUser = this.toWireWithReplay(voiceUser, state);
      this.websocketService.sendToRoom(
        RoomName.dmGroup(dmGroupId),
        ServerEvents.DM_VOICE_USER_JOINED,
        { dmGroupId, user: wireUser },
      );
      if (addedToCall) {
        await this.confirmSent(
          'dm',
          dmGroupId,
          userId,
          state.complete ? wireUser : null,
        );
      } else {
        // Listed already (their entry had lapsed): clients ignore "joined"
        await this.tryTellUpdated('dm', dmGroupId, userId);
      }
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

    await this.tellUpdated('channel', channelId, userId);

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

    await this.tellUpdated('channel', channelId, userId);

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
      const userDataStr = await this.departingData(
        `${this.DM_VOICE_PRESENCE_USER_DATA_PREFIX}:${dmGroupId}:${userId}`,
        `${this.DM_VOICE_PRESENCE_MEMBERS_PREFIX}:${dmGroupId}:members`,
        dmGroupId,
        userId,
        sid,
      );
      if (userDataStr === undefined) return;

      const ended = userDataStr
        ? await this.removeFromDm(
            dmGroupId,
            JSON.parse(userDataStr) as VoicePresenceUser,
            userDataStr,
            false,
            sid ?? (JSON.parse(userDataStr) as VoicePresenceUser).sid ?? '',
          )
        : // The data may only have expired, with the member still listed
          await this.removeExpiredFromDm(dmGroupId, userId, false, sid);
      if (ended) this.emitDmCallEnded(dmGroupId, ended);

      this.logger.log(`User ${userId} left DM voice call ${dmGroupId}`);
    } catch (error) {
      this.logger.error(
        `Failed to leave DM voice call ${dmGroupId} for user ${userId}`,
        error,
      );
      throw error;
    }
  }

  /**
   * Take a user out of a DM call, unless their data is no longer what was read
   * (`data`, '' for expired), and tell the DM. When that ends the call, its
   * sockets hear it here and the caller, who gets the call back, says it to the
   * push side: of two simultaneous leaves only one does.
   */
  private async removeFromDm(
    dmGroupId: string,
    user: VoicePresenceUser,
    data: string,
    rejoining = false,
    leavingSid = '',
  ): Promise<EndedDmCall | undefined> {
    const [removed, ended, ...storedStart] = (await this.redis.eval(
      REMOVE_FROM_DM_SCRIPT,
      9,
      `${this.DM_VOICE_PRESENCE_USER_DATA_PREFIX}:${dmGroupId}:${user.id}`,
      `${this.DM_VOICE_PRESENCE_MEMBERS_PREFIX}:${dmGroupId}:members`,
      `${this.DM_VOICE_PRESENCE_USER_DMS_PREFIX}:${user.id}`,
      ...this.dmCallStartKeys(dmGroupId),
      this.dmDeclinesKey(dmGroupId),
      this.marks.recordingKey(dmGroupId, user.id),
      this.marks.noticeKey(dmGroupId, user.id),
      this.marks.toldKey(dmGroupId, user.id),
      user.id,
      dmGroupId,
      data,
      rejoining ? '1' : '0',
      leavingSid,
    )) as [number, number, ...(string | null)[]];
    if (!removed) return undefined;

    this.websocketService.sendToRoom(
      RoomName.dmGroup(dmGroupId),
      ServerEvents.DM_VOICE_USER_LEFT,
      { dmGroupId, userId: user.id, user: toWireVoiceUser(user) },
    );
    if (!ended) return undefined;

    this.websocketService.sendToRoom(
      RoomName.dmGroup(dmGroupId),
      ServerEvents.DM_VOICE_CALL_ENDED,
      { dmGroupId },
    );
    this.logger.log(`DM voice call ${dmGroupId} ended`);
    return this.callStart(storedStart);
  }

  private emitDmCallEnded(dmGroupId: string, ended: EndedDmCall): void {
    this.eventEmitter.emit(DM_CALL_ENDED, {
      dmGroupId,
      ...ended,
    } satisfies DmCallEndedEvent);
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
   * Get all users currently in a DM voice call. Like getChannelPresence, it
   * only reads.
   */
  async getDmPresence(dmGroupId: string): Promise<VoicePresenceUserDto[]> {
    try {
      const { users } = await this.readMembers(
        `${this.DM_VOICE_PRESENCE_MEMBERS_PREFIX}:${dmGroupId}:members`,
        `${this.DM_VOICE_PRESENCE_USER_DATA_PREFIX}:${dmGroupId}`,
      );

      // Sort by join time, then drop internal fields (sid) and normalise
      // joinedAt the same way the socket payload does.
      users.sort(
        (a, b) =>
          new Date(a.joinedAt).getTime() - new Date(b.joinedAt).getTime(),
      );
      return await this.toWireUsers(dmGroupId, users);
    } catch (error) {
      this.logger.error(
        `Failed to get presence for DM voice call ${dmGroupId}`,
        error,
      );
      throw error;
    }
  }
}
