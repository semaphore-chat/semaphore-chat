import { Injectable, Inject, Logger } from '@nestjs/common';
import { REDIS_CLIENT } from '@/redis/redis.constants';
import Redis from 'ioredis';
import { DatabaseService } from '@/database/database.service';
import { RoomName } from '@/common/utils/room-name.util';
import { WebsocketService } from '@/websocket/websocket.service';
import { ServerEvents } from '@semaphore-chat/shared';
import { Cron, CronExpression } from '@nestjs/schedule';
import type { CommunityPresenceResponseDto } from './dto/presence-response.dto';
import type { PresenceStatus } from '@/common/enums/swagger-enums';

const ONLINE_USERS_SET = 'presence:online-users';
const USER_PRESENCE_KEY_PREFIX = 'presence:user:';
const USER_CONNECTIONS_KEY_PREFIX = 'presence:connections:';
const USER_IDLE_KEY_PREFIX = 'presence:idle:';
const USER_SEEN_KEY_PREFIX = 'presence:seen:';
const USER_STATUS_KEY_PREFIX = 'presence:status:';
const USER_LAST_ACTIVE_KEY_PREFIX = 'presence:last-active:';
const LAST_ACTIVE_TTL_SECONDS = 300; // 5 minutes
const DEFAULT_TTL_SECONDS = 60; // 1 minute, can be adjusted

/**
 * Atomically compute the presence status from the live connections and idle
 * hash, then swap it into the status key. Mirrors computePresenceStatus.
 *
 * KEYS: seen, idle, status
 * ARGV: now, staleAfterMs, graceMs, ttlSeconds
 * Returns {status, previous}.
 */
const UPDATE_STATUS_SCRIPT = `
local seenKey = KEYS[1]
local idleKey = KEYS[2]
local statusKey = KEYS[3]
local now = tonumber(ARGV[1])
local staleAfterMs = tonumber(ARGV[2])
local graceMs = tonumber(ARGV[3])
local ttlSeconds = tonumber(ARGV[4])

local minScore = string.format('%.0f', now - staleAfterMs)
local live = redis.call('ZRANGEBYSCORE', seenKey, minScore, '+inf')
if #live == 0 then
  redis.call('DEL', statusKey)
  return {'offline', false}
end

local idleEntries = redis.call('HGETALL', idleKey)
local idleSince = {}
for i = 1, #idleEntries, 2 do
  idleSince[idleEntries[i]] = idleEntries[i + 1]
end

local allIdle = true
local latestIdleSince = nil
for i = 1, #live do
  local raw = idleSince[live[i]]
  if raw == nil then
    allIdle = false
    break
  end
  local value = nil
  if raw ~= '1' then
    value = tonumber(raw)
  end
  if value == nil then
    value = now
  end
  if latestIdleSince == nil or value > latestIdleSince then
    latestIdleSince = value
  end
end

local status = 'online'
if allIdle then
  local since = latestIdleSince or now
  if now - since >= graceMs then
    status = 'idle'
  end
end

local previous = redis.call('GETSET', statusKey, status)
redis.call('EXPIRE', statusKey, ttlSeconds)
return {status, previous}
`;

/**
 * Atomically take a user whose presence expired out of the online set. A
 * heartbeat that got in first wins, and only one replica is told 1.
 *
 * KEYS: presence, seen, online set, connections, idle, status
 * ARGV: oldest live heartbeat, userId
 */
const EXPIRE_USER_SCRIPT = `
if redis.call('EXISTS', KEYS[1]) == 1 then return 0 end
if redis.call('ZCOUNT', KEYS[2], ARGV[1], '+inf') > 0 then return 0 end
if redis.call('SREM', KEYS[3], ARGV[2]) == 0 then return 0 end
redis.call('DEL', KEYS[2], KEYS[4], KEYS[5], KEYS[6])
return 1
`;

/** How long every live connection must stay idle before the user shows idle. */
export const IDLE_DISPLAY_GRACE_MS = 5 * 60_000;

/** A connection is live if it was seen within three heartbeats. */
export const STALE_AFTER_MS = 90_000;

/**
 * Decide a user's presence from their live connections and the idle start
 * time of each connection. Pure so the rules can be tested directly.
 *
 * - no live connection: offline
 * - every live connection is idle and the latest of them started idling at
 *   least `graceMs` ago: idle (one active device keeps the user online)
 * - otherwise: online
 */
export function computePresenceStatus(
  liveConnections: string[],
  idleSinceByConnection: Record<string, string | undefined>,
  now: number,
  graceMs: number = IDLE_DISPLAY_GRACE_MS,
): PresenceStatus {
  if (liveConnections.length === 0) return 'offline';

  let latestIdleSince: number | null = null;
  for (const connectionId of liveConnections) {
    const raw = idleSinceByConnection[connectionId];
    if (raw === undefined) return 'online';
    // Legacy idle values were '1' (idle since unknown): treat them as now.
    const parsed = raw === '1' ? NaN : Number(raw);
    const idleSince = Number.isFinite(parsed) ? parsed : now;
    if (latestIdleSince === null || idleSince > latestIdleSince) {
      latestIdleSince = idleSince;
    }
  }
  return now - (latestIdleSince ?? now) >= graceMs ? 'idle' : 'online';
}

@Injectable()
export class PresenceService {
  private readonly logger = new Logger(PresenceService.name);

  constructor(
    @Inject(REDIS_CLIENT) private readonly redis: Redis,
    private readonly databaseService: DatabaseService,
    private readonly websocketService: WebsocketService,
  ) {}

  /** The idle-display grace: PRESENCE_IDLE_GRACE_MS when valid, else 5 minutes. */
  private idleGraceMs(): number {
    const raw = process.env.PRESENCE_IDLE_GRACE_MS;
    if (raw === undefined || raw.trim() === '') return IDLE_DISPLAY_GRACE_MS;
    const parsed = Number(raw);
    return Number.isFinite(parsed) && parsed >= 0
      ? parsed
      : IDLE_DISPLAY_GRACE_MS;
  }

  /**
   * Rooms that receive a user's online/offline events: every community the
   * user belongs to, every DM group they are in, and the personal room of
   * each accepted friend. Ids only.
   */
  async presenceAudienceRooms(userId: string): Promise<string[]> {
    const [memberships, dms, friendships] = await Promise.all([
      this.databaseService.membership.findMany({
        where: { userId },
        select: { communityId: true },
      }),
      this.databaseService.directMessageGroupMember.findMany({
        where: { userId },
        select: { groupId: true },
      }),
      this.databaseService.friendship.findMany({
        where: {
          status: 'ACCEPTED',
          OR: [{ userAId: userId }, { userBId: userId }],
        },
        select: { userAId: true, userBId: true },
      }),
    ]);

    const rooms = new Set<string>();
    for (const m of memberships) rooms.add(RoomName.community(m.communityId));
    for (const d of dms) rooms.add(RoomName.dmGroup(d.groupId));
    for (const f of friendships) {
      rooms.add(RoomName.user(f.userAId === userId ? f.userBId : f.userAId));
    }
    return [...rooms];
  }

  /**
   * The ids among `userIds` whose presence `viewerId` may see: the viewer,
   * users sharing a community, accepted friends and DM-group partners.
   */
  async visibleUserIds(
    viewerId: string,
    userIds: string[],
  ): Promise<Set<string>> {
    const visible = new Set<string>();
    if (userIds.length === 0) return visible;
    if (userIds.includes(viewerId)) visible.add(viewerId);
    const others = userIds.filter((id) => id !== viewerId);
    if (others.length === 0) return visible;

    const [myCommunities, myDmGroups, friendships] = await Promise.all([
      this.databaseService.membership.findMany({
        where: { userId: viewerId },
        select: { communityId: true },
      }),
      this.databaseService.directMessageGroupMember.findMany({
        where: { userId: viewerId },
        select: { groupId: true },
      }),
      this.databaseService.friendship.findMany({
        where: {
          status: 'ACCEPTED',
          OR: [
            { userAId: viewerId, userBId: { in: others } },
            { userBId: viewerId, userAId: { in: others } },
          ],
        },
        select: { userAId: true, userBId: true },
      }),
    ]);

    for (const f of friendships) {
      visible.add(f.userAId === viewerId ? f.userBId : f.userAId);
    }

    const [mates, partners] = await Promise.all([
      myCommunities.length
        ? this.databaseService.membership.findMany({
            where: {
              userId: { in: others },
              communityId: { in: myCommunities.map((c) => c.communityId) },
            },
            select: { userId: true },
          })
        : [],
      myDmGroups.length
        ? this.databaseService.directMessageGroupMember.findMany({
            where: {
              userId: { in: others },
              groupId: { in: myDmGroups.map((g) => g.groupId) },
            },
            select: { userId: true },
          })
        : [],
    ]);
    for (const m of mates) visible.add(m.userId);
    for (const p of partners) visible.add(p.userId);
    return visible;
  }

  /**
   * Register a new connection for a user.
   * Returns true if this is the user's first connection (went from offline to online).
   */
  async addConnection(
    userId: string,
    connectionId: string,
    ttlSeconds: number = DEFAULT_TTL_SECONDS,
  ): Promise<boolean> {
    const connectionsKey = USER_CONNECTIONS_KEY_PREFIX + userId;

    // Add connection to user's connections set
    await this.redis.sadd(connectionsKey, connectionId);

    // Set TTL on the connections set
    await this.redis.expire(connectionsKey, ttlSeconds);

    // Get connection count
    const connectionCount = await this.redis.scard(connectionsKey);

    // If this is the first connection, mark user as online
    if (connectionCount === 1) {
      await this.redis.sadd(ONLINE_USERS_SET, userId);
      await this.redis.set(
        USER_PRESENCE_KEY_PREFIX + userId,
        '1',
        'EX',
        ttlSeconds,
      );
      return true; // User went from offline to online
    }

    // Refresh user presence TTL
    await this.redis.set(
      USER_PRESENCE_KEY_PREFIX + userId,
      '1',
      'EX',
      ttlSeconds,
    );
    return false; // User was already online
  }

  /**
   * Remove a connection for a user.
   * Returns true if this was the user's last connection (went from online to offline).
   */
  async removeConnection(
    userId: string,
    connectionId: string,
  ): Promise<boolean> {
    const connectionsKey = USER_CONNECTIONS_KEY_PREFIX + userId;
    const idleKey = USER_IDLE_KEY_PREFIX + userId;
    const seenKey = USER_SEEN_KEY_PREFIX + userId;
    const statusKey = USER_STATUS_KEY_PREFIX + userId;

    // Remove connection from user's connections set, idle hash and seen set
    await this.redis.srem(connectionsKey, connectionId);
    await this.redis.hdel(idleKey, connectionId);
    await this.redis.zrem(seenKey, connectionId);

    // Get remaining connection count
    const connectionCount = await this.redis.scard(connectionsKey);

    // If no connections remain, mark user as offline
    if (connectionCount === 0) {
      await this.redis.srem(ONLINE_USERS_SET, userId);
      await this.redis.del(USER_PRESENCE_KEY_PREFIX + userId);
      await this.redis.del(connectionsKey);
      await this.redis.del(idleKey);
      await this.redis.del(seenKey);
      await this.redis.del(statusKey);
      return true; // User went from online to offline
    }

    return false; // User still has other connections
  }

  /**
   * Record a user's last activity, at most once per five minutes unless forced
   * (when their last connection closes). Never throws: the heartbeat and
   * disconnect paths must not depend on it.
   */
  async touchLastActive(userId: string, force = false): Promise<void> {
    try {
      const key = USER_LAST_ACTIVE_KEY_PREFIX + userId;
      if (force) {
        await this.redis.set(key, '1', 'EX', LAST_ACTIVE_TTL_SECONDS);
      } else {
        const claimed = await this.redis.set(
          key,
          '1',
          'EX',
          LAST_ACTIVE_TTL_SECONDS,
          'NX',
        );
        if (!claimed) return;
      }
      await this.databaseService.user.updateMany({
        where: { id: userId },
        data: { lastActiveAt: new Date() },
      });
    } catch (error) {
      this.logger.error(
        `Failed to update last active for user ${userId}`,
        error instanceof Error ? error.stack : String(error),
      );
    }
  }

  /**
   * Refresh all connections for a user (extend TTL).
   */
  async refreshPresence(
    userId: string,
    ttlSeconds: number = DEFAULT_TTL_SECONDS,
  ): Promise<void> {
    const connectionsKey = USER_CONNECTIONS_KEY_PREFIX + userId;

    // Refresh TTL on connections set and seen set
    await this.redis.expire(connectionsKey, ttlSeconds);
    await this.redis.expire(USER_SEEN_KEY_PREFIX + userId, ttlSeconds);

    // Refresh user presence TTL
    await this.redis.set(
      USER_PRESENCE_KEY_PREFIX + userId,
      '1',
      'EX',
      ttlSeconds,
    );
  }

  /**
   * Mark a user as online and refresh their TTL.
   * @deprecated Use addConnection instead for proper multi-connection tracking
   */
  async setOnline(
    userId: string,
    ttlSeconds: number = DEFAULT_TTL_SECONDS,
  ): Promise<void> {
    // Add to online set
    await this.redis.sadd(ONLINE_USERS_SET, userId);
    // Set/refresh TTL for user
    await this.redis.set(
      USER_PRESENCE_KEY_PREFIX + userId,
      '1',
      'EX',
      ttlSeconds,
    );
  }

  /**
   * Mark a user as offline immediately.
   * @deprecated Use removeConnection instead for proper multi-connection tracking
   */
  async setOffline(userId: string): Promise<void> {
    await this.redis.srem(ONLINE_USERS_SET, userId);
    await this.redis.del(USER_PRESENCE_KEY_PREFIX + userId);
    await this.redis.del(USER_CONNECTIONS_KEY_PREFIX + userId);
    await this.redis.del(USER_IDLE_KEY_PREFIX + userId);
    await this.redis.del(USER_SEEN_KEY_PREFIX + userId);
    await this.redis.del(USER_STATUS_KEY_PREFIX + userId);
  }

  /**
   * Set the idle state for a specific connection. While idle, the hash value is
   * the millisecond timestamp when that connection started idling; HSETNX keeps
   * the first time across repeated heartbeats.
   * TTL matches the connections key so orphaned idle hashes expire automatically.
   */
  async setConnectionIdle(
    userId: string,
    connectionId: string,
    idle: boolean,
    ttlSeconds: number = DEFAULT_TTL_SECONDS,
  ): Promise<void> {
    const idleKey = USER_IDLE_KEY_PREFIX + userId;
    if (idle) {
      const set = await this.redis.hsetnx(
        idleKey,
        connectionId,
        String(Date.now()),
      );
      // A value from before idle start times ('1') is replaced once, so a
      // connection idle across the upgrade can still turn idle after the grace.
      if (!set) {
        const since = await this.redis.hget(idleKey, connectionId);
        if (
          since === '1' ||
          (since !== null && !Number.isFinite(Number(since)))
        ) {
          await this.redis.hset(idleKey, connectionId, String(Date.now()));
        }
      }
    } else {
      await this.redis.hdel(idleKey, connectionId);
    }
    // Refresh TTL to prevent orphaned idle hashes if cleanup cron doesn't fire
    await this.redis.expire(idleKey, ttlSeconds);
  }

  /**
   * Record that a connection was seen (a heartbeat) and prune connections not
   * seen within STALE_AFTER_MS. TTL matches the connections key.
   */
  async touchSeen(
    userId: string,
    connectionId: string,
    now: number = Date.now(),
    ttlSeconds: number = DEFAULT_TTL_SECONDS,
  ): Promise<void> {
    const seenKey = USER_SEEN_KEY_PREFIX + userId;
    await this.redis.zadd(seenKey, now, connectionId);
    await this.redis.zremrangebyscore(seenKey, '-inf', now - STALE_AFTER_MS);
    await this.redis.expire(seenKey, ttlSeconds);
  }

  /**
   * Compute a user's presence status from their live connections and idle
   * start times in one MULTI round trip.
   */
  async computeStatus(
    userId: string,
    now: number = Date.now(),
  ): Promise<PresenceStatus> {
    const results = await this.redis
      .multi()
      .zrangebyscore(
        USER_SEEN_KEY_PREFIX + userId,
        now - STALE_AFTER_MS,
        '+inf',
      )
      .hgetall(USER_IDLE_KEY_PREFIX + userId)
      .exec();

    const live = (results?.[0]?.[1] as string[] | undefined) ?? [];
    const idle =
      (results?.[1]?.[1] as Record<string, string> | undefined) ?? {};
    return computePresenceStatus(live, idle, now, this.idleGraceMs());
  }

  /**
   * Recompute and store the user's broadcast status in one atomic Lua script:
   * the computation reads the same snapshot it swaps into the status key, so
   * a replica holding an old computation cannot overwrite a newer status.
   */
  async updateStatus(
    userId: string,
    now: number = Date.now(),
    ttlSeconds: number = DEFAULT_TTL_SECONDS,
  ): Promise<{ changed: boolean; status: PresenceStatus }> {
    const result = (await this.redis.eval(
      UPDATE_STATUS_SCRIPT,
      3,
      USER_SEEN_KEY_PREFIX + userId,
      USER_IDLE_KEY_PREFIX + userId,
      USER_STATUS_KEY_PREFIX + userId,
      String(now),
      String(STALE_AFTER_MS),
      String(this.idleGraceMs()),
      String(ttlSeconds),
    )) as [PresenceStatus, string | null];
    const [status, previous] = result;
    if (status === 'offline') return { changed: false, status };
    return { changed: previous !== status, status };
  }

  /** The stored status key, or null when unset. */
  async currentStatus(userId: string): Promise<string | null> {
    return (await this.redis.get(USER_STATUS_KEY_PREFIX + userId)) ?? null;
  }

  /**
   * Check if a user is actively using the app (online + at least one non-idle connection).
   * Used to decide whether to suppress push notifications.
   *
   * Note: There is a small TOCTOU window between smembers and hmget where a connection
   * could be added/removed. This is acceptable for push suppression — worst case is an
   * occasional extra or missed push, compensated by the in-app WebSocket notification.
   */
  async isActive(userId: string): Promise<boolean> {
    // Must be online first
    const online = await this.isOnline(userId);
    if (!online) return false;

    const seenKey = USER_SEEN_KEY_PREFIX + userId;
    const seenExists = await this.redis.exists(seenKey);
    let liveConnections: string[];
    if (!seenExists) {
      // Rolling-deploy fallback: replicas from before seen-tracking don't write
      // presence:seen:<uid>. Remove this fallback one release later.
      liveConnections = await this.redis.smembers(
        USER_CONNECTIONS_KEY_PREFIX + userId,
      );
    } else {
      // Only live connections count: a crashed replica's stale socket id must
      // not hold the user active forever.
      liveConnections = await this.redis.zrangebyscore(
        seenKey,
        Date.now() - STALE_AFTER_MS,
        '+inf',
      );
    }
    if (liveConnections.length === 0) return false;

    // Check idle hash — if ANY live connection is NOT in the idle hash, user is active
    const idleKey = USER_IDLE_KEY_PREFIX + userId;
    const idleValues = await this.redis.hmget(idleKey, ...liveConnections);

    // idleValues[i] is non-null if connection i is idle, null if not idle
    return idleValues.some((v) => v === null);
  }

  /**
   * Check if a user is online (TTL not expired).
   */
  async isOnline(userId: string): Promise<boolean> {
    const exists = await this.redis.get(USER_PRESENCE_KEY_PREFIX + userId);
    return !!exists;
  }

  /**
   * Check online status for multiple users in a single Redis round-trip.
   */
  async areOnline(userIds: string[]): Promise<Record<string, boolean>> {
    if (userIds.length === 0) return {};
    const keys = userIds.map((id) => USER_PRESENCE_KEY_PREFIX + id);
    const results = await this.redis.mget(...keys);
    const presence: Record<string, boolean> = {};
    userIds.forEach((id, i) => {
      presence[id] = !!results[i];
    });
    return presence;
  }

  /**
   * Get all currently online user IDs.
   */
  async getOnlineUsers(): Promise<string[]> {
    return this.redis.smembers(ONLINE_USERS_SET);
  }

  /**
   * Check which of `userIds` have the idle status in a single Redis round-trip.
   */
  async areIdle(userIds: string[]): Promise<Record<string, boolean>> {
    if (userIds.length === 0) return {};
    const keys = userIds.map((id) => USER_STATUS_KEY_PREFIX + id);
    const results = await this.redis.mget(...keys);
    const idle: Record<string, boolean> = {};
    userIds.forEach((id, i) => {
      idle[id] = results[i] === 'idle';
    });
    return idle;
  }

  /**
   * Single-user presence: offline, idle or online, from one batched MGET.
   */
  async getUserStatus(userId: string): Promise<PresenceStatus> {
    const [presence, status] = await this.redis.mget(
      USER_PRESENCE_KEY_PREFIX + userId,
      USER_STATUS_KEY_PREFIX + userId,
    );
    if (!presence) return 'offline';
    return status === 'idle' ? 'idle' : 'online';
  }

  /**
   * Who of one community is online now (and who of them is idle), plus the
   * community's size. Fixed-cost round trips regardless of member count: one
   * ids-only query for the membership rows, one batched MGET over their
   * presence keys, and one over the online ids' status keys.
   *
   * Authorization is the controller's job (READ_MEMBER on the community): the
   * caller shares the community with every id returned, which is exactly the
   * visibility visibleUserIds would grant.
   */
  async getCommunityPresence(
    communityId: string,
  ): Promise<CommunityPresenceResponseDto> {
    const members = await this.databaseService.membership.findMany({
      where: { communityId },
      select: { userId: true },
    });
    if (members.length === 0) {
      return {
        onlineUserIds: [],
        idleUserIds: [],
        onlineCount: 0,
        memberCount: 0,
      };
    }

    const memberIds = members.map((m) => m.userId);
    const online = await this.areOnline(memberIds);
    const onlineUserIds = memberIds.filter((id) => online[id]);
    const idle = await this.areIdle(onlineUserIds);
    return {
      onlineUserIds,
      idleUserIds: onlineUserIds.filter((id) => idle[id]),
      onlineCount: onlineUserIds.length,
      memberCount: memberIds.length,
    };
  }

  /**
   * Remove users from the online set whose TTL has expired, and tell the
   * people who can see them: a backend that died never ran the disconnect.
   * Runs every minute, safely on every replica.
   */
  @Cron(CronExpression.EVERY_MINUTE)
  async cleanupExpired(): Promise<void> {
    const userIds = await this.getOnlineUsers();

    for (const userId of userIds) {
      // Check if user's presence key still exists
      const presenceExists = await this.redis.get(
        USER_PRESENCE_KEY_PREFIX + userId,
      );
      if (presenceExists) continue;

      // A live connection seen by a replica still writing seen keys means the
      // user is not gone: the script leaves their keys alone.
      const removed = await this.redis.eval(
        EXPIRE_USER_SCRIPT,
        6,
        USER_PRESENCE_KEY_PREFIX + userId,
        USER_SEEN_KEY_PREFIX + userId,
        ONLINE_USERS_SET,
        USER_CONNECTIONS_KEY_PREFIX + userId,
        USER_IDLE_KEY_PREFIX + userId,
        USER_STATUS_KEY_PREFIX + userId,
        String(Date.now() - STALE_AFTER_MS),
        userId,
      );
      if (removed !== 1) continue;

      try {
        await this.announceExpired(userId);
      } catch (error) {
        this.logger.error(
          `Failed to announce that user ${userId} went offline`,
          error instanceof Error ? error.stack : String(error),
        );
      }
    }
  }

  private async announceExpired(userId: string): Promise<void> {
    const user = await this.databaseService.user.findUnique({
      where: { id: userId },
      select: { username: true, displayName: true, avatarUrl: true },
    });
    if (!user) return;
    const rooms = await this.presenceAudienceRooms(userId);
    // They may have reconnected during the lookups
    if (rooms.length === 0 || (await this.isOnline(userId))) return;
    this.websocketService.sendToRooms(rooms, ServerEvents.USER_OFFLINE, {
      userId,
      username: user.username,
      displayName: user.displayName,
      avatarUrl: user.avatarUrl,
      status: 'offline',
    });
  }
}
