import { Injectable, Logger, OnModuleDestroy } from '@nestjs/common';
import { OnEvent } from '@nestjs/event-emitter';
import { ChannelType } from '@prisma/client';
import { WebsocketService } from '@/websocket/websocket.service';
import { DatabaseService } from '@/database/database.service';
import { VoicePresenceService } from '@/voice-presence/voice-presence.service';
import { LivekitService } from '@/livekit/livekit.service';
import { publishGrantFor } from '@/livekit/publish-grant.util';
import {
  ServerEvents,
  type FriendshipPayload,
  type ServerToClientEvents,
} from '@semaphore-chat/shared';
import { RoomName } from '@/common/utils/room-name.util';
import { ChannelAccessService } from '@/roles/channel-access.service';
import {
  RoomEvents,
  MembershipCreatedEvent,
  MembershipRemovedEvent,
  ModerationUserBannedEvent,
  ModerationUserKickedEvent,
  ModerationTimeoutChangedEvent,
  ModerationTimeoutExpiredEvent,
  ChannelCreatedEvent,
  ChannelDeletedEvent,
  ChannelVisibilityChangedEvent,
  ChannelMembershipCreatedEvent,
  ChannelMembershipRemovedEvent,
  DmGroupCreatedEvent,
  DmGroupMemberAddedEvent,
  DmGroupMemberLeftEvent,
  FriendshipChangedEvent,
  AliasGroupCreatedEvent,
  AliasGroupUpdatedEvent,
  AliasGroupMemberAddedEvent,
  AliasGroupMemberRemovedEvent,
  AliasGroupDeletedEvent,
  AliasGroupMembersUpdatedEvent,
  CustomEmojiChangedEvent,
  EntranceSoundUpdatedEvent,
  SoundboardSoundChangedEvent,
  SoundboardSoundPlayedEvent,
  SoundboardSoundStoppedEvent,
  WebhookChangedEvent,
  CommunityUpdatedEvent,
  CommunityDeletedEvent,
  RoleCreatedEvent,
  RoleUpdatedEvent,
  RoleDeletedEvent,
  RoleAssignedEvent,
  RoleUnassignedEvent,
  InstanceRolesUpdatedEvent,
  UserBlocksChangedEvent,
  UserProfileUpdatedEvent,
} from './room-subscription.events';

/** How often a channel room is re-synced while its access keeps changing. */
const MAX_SYNC_ROUNDS = 5;

/** Waits before the first retries of a failed room sync, then every minute. */
const SYNC_RETRY_DELAYS_MS = [1_000, 5_000, 30_000];
const SYNC_RETRY_INTERVAL_MS = 60_000;

/**
 * The latest sync of one channel room, or of one user's rooms for a role.
 * Kept while it runs or waits to be retried; a newer sync replaces it, which
 * is how an older one knows it is outdated.
 */
interface SyncState {
  failing: boolean;
  timer?: NodeJS.Timeout;
  /** Channels a failed user sync took the sockets out of. */
  closed?: string[];
}

/** How many users one room call or delete covers. */
const ROOM_CHUNK = 500;

const chunks = <T>(items: T[]): T[][] =>
  Array.from({ length: Math.ceil(items.length / ROOM_CHUNK) }, (_, i) =>
    items.slice(i * ROOM_CHUNK, (i + 1) * ROOM_CHUNK),
  );

type RoomPlan = NonNullable<
  Awaited<ReturnType<ChannelAccessService['roomPlan']>>
>;

const sameIds = (a: string[], b: string[]) => {
  const other = new Set(b);
  return a.length === b.length && a.every((id) => other.has(id));
};

/** Whether two plans put the same sockets in the room. */
function samePlan(a: RoomPlan, b: RoomPlan): boolean {
  if (a.everyone || b.everyone) return a.everyone === b.everyone;
  return sameIds(a.viewers, b.viewers) && sameIds(a.nonViewers, b.nonViewers);
}

/** The wire shape of every friendship event, from the domain event. */
const friendshipPayload = ({
  friendshipId,
  userAId,
  userBId,
}: FriendshipChangedEvent): FriendshipPayload => ({
  friendshipId,
  userAId,
  userBId,
});

/** Who hears a friendship change: both people, on their own rooms. */
const friendshipRecipients = ({
  userAId,
  userBId,
}: FriendshipChangedEvent): string[] => [userAId, userBId];

/**
 * Centralized handler for all WebSocket room subscription changes.
 *
 * Services emit domain events (e.g. 'membership.created'); this handler
 * translates them into Socket.IO room joins/leaves so clients receive
 * the correct real-time events without any client-side subscription logic.
 */
@Injectable()
export class RoomSubscriptionHandler implements OnModuleDestroy {
  private readonly logger = new Logger(RoomSubscriptionHandler.name);
  private readonly syncs = new Map<string, SyncState>();

  constructor(
    private readonly websocketService: WebsocketService,
    private readonly databaseService: DatabaseService,
    private readonly voicePresenceService: VoicePresenceService,
    private readonly livekitService: LivekitService,
    private readonly channelAccessService: ChannelAccessService,
  ) {}

  // =========================================================================
  // Community Membership
  // =========================================================================

  @OnEvent(RoomEvents.MEMBERSHIP_CREATED)
  async onMembershipCreated({
    userId,
    communityId,
  }: MembershipCreatedEvent): Promise<void> {
    const visibleChannelIds = await this.channelAccessService.visibleChannelIds(
      userId,
      communityId,
    );

    const roomsToJoin = [
      RoomName.community(communityId),
      ...visibleChannelIds.map((id) => RoomName.channel(id)),
    ];

    this.websocketService.joinSocketsToRoom(RoomName.user(userId), roomsToJoin);

    // Read access again after the join: a removal or a hide that committed
    // after the first read (and ran its own resync before this join) would
    // otherwise leave the sockets in rooms the user lost. A change that
    // commits after this read does its own resync.
    const now = await this.channelAccessService.currentAccess(userId, [
      communityId,
    ]);
    const roomsToLeave = [
      ...(now.communityIds.has(communityId)
        ? []
        : [RoomName.community(communityId)]),
      ...visibleChannelIds
        .filter((id) => !now.channelIds.has(id))
        .map((id) => RoomName.channel(id)),
    ];
    if (roomsToLeave.length > 0) {
      this.websocketService.removeSocketsFromRoom(
        RoomName.user(userId),
        roomsToLeave,
      );
    }
    if (!now.communityIds.has(communityId)) {
      this.logger.debug(
        `User ${userId} is no longer a member of ${communityId}: left its rooms again`,
      );
      return;
    }

    // Notify the user's UI to refresh the community list
    this.websocketService.sendToRoom(
      RoomName.user(userId),
      ServerEvents.MEMBER_ADDED_TO_COMMUNITY,
      { communityId, userId },
    );

    this.logger.debug(
      `User ${userId} joined rooms for community ${communityId} (${roomsToJoin.length} rooms)`,
    );
  }

  @OnEvent(RoomEvents.MEMBERSHIP_REMOVED)
  async onMembershipRemoved({
    userId,
    communityId,
  }: MembershipRemovedEvent): Promise<void> {
    const [channels, aliasGroups] = await Promise.all([
      this.databaseService.channel.findMany({
        where: { communityId },
        select: { id: true },
      }),
      this.databaseService.aliasGroup.findMany({
        where: { communityId },
        select: { id: true },
      }),
    ]);

    const roomsToLeave = [
      RoomName.community(communityId),
      ...channels.map((ch) => RoomName.channel(ch.id)),
      ...aliasGroups.map((ag) => RoomName.aliasGroup(ag.id)),
    ];

    this.websocketService.removeSocketsFromRoom(
      RoomName.user(userId),
      roomsToLeave,
    );

    this.logger.debug(
      `User ${userId} left rooms for community ${communityId} (${roomsToLeave.length} rooms)`,
    );
  }

  // =========================================================================
  // Moderation (Ban / Kick)
  // =========================================================================

  @OnEvent(RoomEvents.MODERATION_USER_BANNED)
  async onUserBanned({
    userId,
    communityId,
  }: ModerationUserBannedEvent): Promise<void> {
    await this.onMembershipRemoved({ userId, communityId });
    await this.removeUserFromCommunityVoice(userId, communityId);
  }

  @OnEvent(RoomEvents.MODERATION_USER_KICKED)
  async onUserKicked({
    userId,
    communityId,
  }: ModerationUserKickedEvent): Promise<void> {
    await this.onMembershipRemoved({ userId, communityId });
    await this.removeUserFromCommunityVoice(userId, communityId);
  }

  /**
   * A timeout was applied or removed: recompute what the user may publish in
   * every voice channel of the community they're connected to (listen-only
   * while timed out). Errors are logged, never thrown.
   */
  @OnEvent(RoomEvents.MODERATION_TIMEOUT_CHANGED)
  async onTimeoutChanged({
    userId,
    communityId,
  }: ModerationTimeoutChangedEvent): Promise<void> {
    try {
      const connected = await this.connectedVoiceRooms(userId);
      if (connected.length === 0) return;
      const channels = await this.databaseService.channel.findMany({
        where: { communityId, id: { in: connected } },
        select: { id: true },
      });
      for (const { id } of channels) {
        const caps = await this.channelAccessService.channelCapabilities(
          userId,
          id,
        );
        await this.livekitService.updatePublishPermissions(
          id,
          userId,
          caps
            ? publishGrantFor(
                caps,
                await this.voicePresenceService.isServerMuted(id, userId),
              )
            : { canPublish: false },
        );
      }
    } catch (error) {
      this.logger.error(
        `Failed to update voice permissions of ${userId} in community ${communityId}`,
        error,
      );
    }
  }

  /**
   * A timeout ran out by itself: send the same event a moderator lifting it
   * early sends, marked `expired` so clients can tell the two apart.
   */
  @OnEvent(RoomEvents.MODERATION_TIMEOUT_EXPIRED)
  onTimeoutExpired({
    userId,
    communityId,
    moderatorId,
  }: ModerationTimeoutExpiredEvent): void {
    // Who set it goes to the target only, as for a moderator lifting it
    this.websocketService.sendToRoom(
      RoomName.user(userId),
      ServerEvents.TIMEOUT_REMOVED,
      { communityId, userId, moderatorId, expired: true },
    );
    this.websocketService.sendToRoom(
      RoomName.community(communityId),
      ServerEvents.TIMEOUT_REMOVED,
      { communityId, userId, expired: true },
    );
    this.logger.debug(
      `Timeout of ${userId} in community ${communityId} expired`,
    );
  }

  /**
   * The rooms the user is connected to: the voice presence index merged with
   * LiveKit's own participant lists. A user can clear their presence (the
   * REST leave) while staying connected, so presence alone can't be trusted
   * to find them; LiveKit can't always be listed, so it's not alone either.
   * May include DM rooms: callers intersect with the community's channels.
   */
  private async connectedVoiceRooms(userId: string): Promise<string[]> {
    const [presence, livekitRooms] = await Promise.all([
      this.voicePresenceService.getUserVoiceChannels(userId),
      this.livekitService.listParticipantRooms(userId),
    ]);
    return [
      ...new Set([
        ...presence,
        ...livekitRooms.map(({ roomName }) => roomName),
      ]),
    ];
  }

  /**
   * Remove a user from all voice channels in a community.
   * Handles both LiveKit session ejection and Redis voice presence cleanup.
   * Errors are logged but never thrown — moderation actions must not fail
   * because of voice cleanup issues.
   */
  private async removeUserFromCommunityVoice(
    userId: string,
    communityId: string,
  ): Promise<void> {
    try {
      const userVoiceChannels = await this.connectedVoiceRooms(userId);

      if (userVoiceChannels.length === 0) {
        return;
      }

      const communityVoiceChannels =
        await this.databaseService.channel.findMany({
          where: {
            communityId,
            type: ChannelType.VOICE,
            id: { in: userVoiceChannels },
          },
          select: { id: true },
        });

      const channelsToRemoveFrom = communityVoiceChannels.map((ch) => ch.id);

      if (channelsToRemoveFrom.length === 0) {
        return;
      }

      await Promise.allSettled(
        channelsToRemoveFrom.map((channelId) =>
          Promise.allSettled([
            this.livekitService.removeParticipant(channelId, userId),
            this.voicePresenceService.leaveVoiceChannel(channelId, userId),
          ]),
        ),
      );

      this.logger.log(
        `Removed user ${userId} from ${channelsToRemoveFrom.length} voice channel(s) in community ${communityId}`,
      );
    } catch (error) {
      this.logger.error(
        `Failed to remove user ${userId} from voice channels in community ${communityId}`,
        error,
      );
    }
  }

  // =========================================================================
  // Channel Lifecycle
  // =========================================================================

  @OnEvent(RoomEvents.CHANNEL_CREATED)
  async onChannelCreated({ channelId }: ChannelCreatedEvent): Promise<void> {
    await this.syncChannelRoom(channelId);
  }

  @OnEvent(RoomEvents.CHANNEL_VISIBILITY_CHANGED)
  async onChannelVisibilityChanged({
    channelId,
    communityId,
  }: ChannelVisibilityChangedEvent): Promise<void> {
    await this.syncChannelRoom(channelId);
    // Its permissions changed (overwrites, preset): re-clamp what those
    // still in its call may publish, and remove who lost JOIN_CHANNEL
    await this.resyncVoiceGrants(communityId, { channelIds: [channelId] });
  }

  /**
   * Make the channel's socket room hold exactly its viewers
   * (ChannelAccessService): when everyone can see it, join the whole
   * community room; otherwise join the viewers and remove everyone else, so
   * a user who lost access stops receiving the channel's messages. Never
   * throws. If access can't be read, the room is emptied, and it is tried
   * again until it can.
   */
  private async syncChannelRoom(channelId: string): Promise<void> {
    const key = `channel:${channelId}`;
    const what = `the room of channel ${channelId}`;
    const state = this.startSync(key);
    const current = () => this.syncs.get(key) === state;
    const sync = async () => {
      try {
        await this.applyChannelRoom(channelId, current);
      } catch (error) {
        // Nobody can be confirmed. An outdated sync leaves the room to the
        // newer one: emptying it here would undo that one's joins.
        if (current()) {
          const room = RoomName.channel(channelId);
          this.websocketService.removeSocketsFromRoom(room, room);
        }
        throw error;
      }
    };
    try {
      await sync();
      this.finishSync(key, state, what);
    } catch (error) {
      this.logger.error(`Failed to sync ${what}`, error);
      this.retrySync(key, state, what, sync);
    }
  }

  private async applyChannelRoom(
    channelId: string,
    current: () => boolean,
  ): Promise<void> {
    let plan = await this.channelAccessService.roomPlan(channelId);
    for (let round = 1; plan; round++) {
      await this.applyRoomPlan(channelId, plan, current);
      // Read the plan again: a change that committed after the first read
      // and ran its own resync before this one's joins would otherwise be
      // undone. A change that commits after this read does its own resync.
      const next = await this.channelAccessService.roomPlan(channelId);
      if (!current() || !next || samePlan(plan, next)) return;
      if (round >= MAX_SYNC_ROUNDS) {
        this.logger.error(
          `Room of channel ${channelId} did not settle after ${MAX_SYNC_ROUNDS} rounds`,
        );
        return;
      }
      plan = next;
    }
  }

  private async applyRoomPlan(
    channelId: string,
    plan: RoomPlan,
    current: () => boolean,
  ): Promise<void> {
    // A newer sync has read the access since this plan was made
    if (!current()) return;
    const room = RoomName.channel(channelId);
    if (plan.everyone) {
      this.websocketService.joinSocketsToRoom(
        RoomName.community(plan.communityId),
        room,
      );
      return;
    }
    for (const userIds of chunks(plan.nonViewers)) {
      this.websocketService.removeSocketsFromRoom(
        userIds.map((id) => RoomName.user(id)),
        room,
      );
    }
    // Users who lost access also lose their thread subscriptions here
    for (const userIds of chunks(plan.nonViewers)) {
      await this.databaseService.threadSubscriber.deleteMany({
        where: { userId: { in: userIds }, parentMessage: { channelId } },
      });
    }
    if (!current()) return;
    for (const userIds of chunks(plan.viewers)) {
      this.websocketService.joinSocketsToRoom(
        userIds.map((id) => RoomName.user(id)),
        room,
      );
    }
    // ...and leave the call, if it's a voice channel they're connected to
    await this.removeFromVoiceChannel(channelId, plan.nonViewers);
    this.logger.debug(
      `Synced room for channel ${channelId}: ${plan.viewers.length} viewers, ${plan.nonViewers.length} removed`,
    );
  }

  /**
   * One person was given (`held`) or lost a role: put their sockets in (or out
   * of) the channels where that role decides View, and tell their clients
   * about those whose visibility changed. Their calls are handled by
   * resyncVoiceGrants. Never throws. If access can't be read, their sockets
   * leave every channel that may be hidden from them, and it is tried again
   * until it can.
   */
  private async syncUserChannelRooms(
    communityId: string,
    userId: string,
    roleId: string,
    held: boolean,
  ): Promise<void> {
    // Per role too: a sync for another role covers other channels and sends
    // other events, so it doesn't replace this one
    const key = `user:${userId}:${communityId}:${roleId}`;
    const what = `the channel rooms of ${userId}`;
    const state = this.startSync(key);
    const current = () => this.syncs.get(key) === state;
    const sync = () =>
      this.applyUserChannelRooms(
        communityId,
        userId,
        roleId,
        held,
        current,
        state.closed,
      );
    try {
      await sync();
      this.finishSync(key, state, what);
      return;
    } catch (error) {
      this.logger.error(
        `Failed to sync the channel rooms of ${userId} after a role change`,
        error,
      );
    }
    if (!current()) return;
    const closed = await this.closeChannelRooms(communityId, userId, current);
    if (!current()) return;
    if (!closed) {
      this.syncs.delete(key);
      return;
    }
    state.closed = [...new Set([...(state.closed ?? []), ...closed])];
    this.retrySync(key, state, what, sync);
  }

  private async applyUserChannelRooms(
    communityId: string,
    userId: string,
    roleId: string,
    held: boolean,
    current: () => boolean,
    closed: string[] = [],
  ): Promise<void> {
    const affected = [
      ...new Set([
        ...(await this.channelAccessService.channelsAffectedByRole(
          communityId,
          roleId,
        )),
        ...closed,
      ]),
    ];
    if (affected.length === 0) return;
    const visibleNow = async () => {
      const { channelIds } = await this.channelAccessService.currentAccess(
        userId,
        [communityId],
      );
      return affected.filter((id) => channelIds.has(id));
    };

    let visible = await visibleNow();
    for (let round = 1; ; round++) {
      // A newer sync has read the access since
      if (!current()) return;
      const lost = affected.filter((id) => !visible.includes(id));
      if (lost.length > 0) {
        this.websocketService.removeSocketsFromRoom(
          RoomName.user(userId),
          lost.map((id) => RoomName.channel(id)),
        );
      }
      if (visible.length > 0) {
        this.websocketService.joinSocketsToRoom(
          RoomName.user(userId),
          visible.map((id) => RoomName.channel(id)),
        );
      }
      // Read again, as in syncChannelRoom: a change that committed meanwhile
      // may have run its own resync before these joins
      const next = await visibleNow();
      if (sameIds(visible, next)) break;
      visible = next;
      if (round >= MAX_SYNC_ROUNDS) {
        this.logger.error(
          `Rooms of ${userId} did not settle after ${MAX_SYNC_ROUNDS} rounds`,
        );
        break;
      }
    }

    const lost = affected.filter((id) => !visible.includes(id));
    if (lost.length > 0) {
      await this.databaseService.threadSubscriber.deleteMany({
        where: { userId, parentMessage: { channelId: { in: lost } } },
      });
    }
    // Only real changes: an event for a channel they never saw would give
    // away its id
    const before = await this.channelAccessService.visibleChannelIdsWithRole(
      userId,
      communityId,
      roleId,
      !held,
    );
    for (const channelId of affected) {
      const sees = visible.includes(channelId);
      if (sees === before.has(channelId)) continue;
      this.websocketService.sendToRoom(
        RoomName.user(userId),
        sees
          ? ServerEvents.PRIVATE_CHANNEL_ADDED
          : ServerEvents.PRIVATE_CHANNEL_REMOVED,
        { communityId, channelId },
      );
    }
  }

  /**
   * Takes the user's sockets out of every channel of the community that not
   * everyone sees, or out of all of them if that can't be told. Returns those
   * ids, or null if not even they can be read: then the sockets are
   * disconnected, and join afresh when they reconnect. Does neither once
   * `current` says a newer sync has started.
   */
  private async closeChannelRooms(
    communityId: string,
    userId: string,
    current: () => boolean,
  ): Promise<string[] | null> {
    let ids: string[];
    try {
      const channels = await this.databaseService.channel.findMany({
        where: { communityId },
        select: { id: true },
      });
      ids = channels.map((c) => c.id);
    } catch (error) {
      this.logger.error(
        `Failed to read the channels of ${communityId}, disconnecting ${userId}`,
        error,
      );
      if (current()) {
        this.websocketService.disconnectSockets(RoomName.user(userId));
      }
      return null;
    }
    try {
      const open =
        await this.channelAccessService.publicChannelIds(communityId);
      ids = ids.filter((id) => !open.has(id));
    } catch (error) {
      this.logger.error(
        `Failed to read the open channels of ${communityId}`,
        error,
      );
    }
    if (ids.length > 0 && current()) {
      this.websocketService.removeSocketsFromRoom(
        RoomName.user(userId),
        ids.map((id) => RoomName.channel(id)),
      );
    }
    return ids;
  }

  /** A new sync for `key`: the pending retry of an older one is dropped. */
  private startSync(key: string): SyncState {
    const old = this.syncs.get(key);
    clearTimeout(old?.timer);
    const state = { failing: old?.failing ?? false, closed: old?.closed };
    this.syncs.set(key, state);
    return state;
  }

  private finishSync(key: string, state: SyncState, what: string): void {
    if (this.syncs.get(key) !== state) return;
    if (state.failing) this.logger.log(`Synced ${what} again`);
    this.syncs.delete(key);
  }

  /** Gives access back once it can be read again, however long that takes. */
  private retrySync(
    key: string,
    state: SyncState,
    what: string,
    sync: () => Promise<void>,
    attempt = 0,
  ): void {
    if (this.syncs.get(key) !== state) return;
    state.failing = true;
    state.timer = setTimeout(() => {
      sync().then(
        () => this.finishSync(key, state, what),
        () => this.retrySync(key, state, what, sync, attempt + 1),
      );
    }, SYNC_RETRY_DELAYS_MS[attempt] ?? SYNC_RETRY_INTERVAL_MS);
    state.timer.unref();
  }

  onModuleDestroy(): void {
    for (const { timer } of this.syncs.values()) clearTimeout(timer);
    this.syncs.clear();
  }

  /**
   * Disconnect the given users (who can no longer view the channel) from its
   * LiveKit room and clear their voice presence there, so they stop hearing
   * the call and other clients see them leave. "Connected" is the union of
   * the presence index and LiveKit's own participant list (presence can
   * lapse while a client stays connected). Only community members are ever
   * passed in, so LiveKit's egress/ingress participants are never touched.
   * Only VOICE channels have rooms; DM calls never come through here.
   * Best effort: errors are logged, never thrown.
   */
  private async removeFromVoiceChannel(
    channelId: string,
    lostViewUserIds: string[],
  ): Promise<void> {
    if (lostViewUserIds.length === 0) return;
    try {
      const channel = await this.databaseService.channel.findUnique({
        where: { id: channelId },
        select: { type: true },
      });
      if (channel?.type !== ChannelType.VOICE) return;

      const [presence, participants] = await Promise.all([
        this.voicePresenceService.getChannelPresence(channelId),
        this.livekitService.listParticipantIdentities(channelId),
      ]);
      const connected = new Set([
        ...presence.map((p) => p.id),
        ...participants,
      ]);
      const toRemove = lostViewUserIds.filter((id) => connected.has(id));
      if (toRemove.length === 0) return;

      await Promise.allSettled(
        toRemove.map((userId) =>
          Promise.allSettled([
            this.livekitService.removeParticipant(channelId, userId),
            this.voicePresenceService.leaveVoiceChannel(channelId, userId),
          ]),
        ),
      );
      this.logger.log(
        `Removed ${toRemove.length} user(s) who lost access from voice channel ${channelId}`,
      );
    } catch (error) {
      this.logger.error(
        `Failed to remove users who lost access from voice channel ${channelId}`,
        error,
      );
    }
  }

  /**
   * Community-wide resyncs running now, per community; `dirty` = another
   * change arrived meanwhile, so one more pass runs after this one.
   */
  private readonly communityResyncs = new Map<
    string,
    { running: Promise<void>; dirty: boolean }
  >();

  /**
   * resyncVoiceGrants for the whole community, coalesced: at most one runs
   * per community at a time, and at most one more is queued behind it. A
   * role reorder emits ROLE_UPDATED once per role; without this each would
   * start a full resync (LiveKit calls per voice channel and participant)
   * at once. A queued pass reads the state after every change it covers.
   * Per process: each replica coalesces its own events.
   */
  private resyncCommunityVoiceGrants(communityId: string): Promise<void> {
    const current = this.communityResyncs.get(communityId);
    if (current) {
      current.dirty = true;
      return current.running;
    }
    const entry = { running: Promise.resolve(), dirty: true };
    this.communityResyncs.set(communityId, entry);
    entry.running = (async () => {
      try {
        while (entry.dirty) {
          entry.dirty = false;
          await this.resyncVoiceGrants(communityId);
        }
      } finally {
        this.communityResyncs.delete(communityId);
      }
    })();
    return entry.running;
  }

  /**
   * Re-apply each connected participant's voice grant from their current
   * channel capabilities (roles, overwrites, timeout, server mute): clamp
   * what they may publish, or remove them from the call when they lost
   * JOIN_CHANNEL. Covers the community's VOICE channels (or `channelIds`),
   * and every participant (or just `userIds`). Connected = presence merged
   * with LiveKit's participant list; only community members are touched, so
   * egress/ingress participants never are. Best effort: logged, never thrown.
   */
  private async resyncVoiceGrants(
    communityId: string,
    scope: { channelIds?: string[]; userIds?: string[] } = {},
  ): Promise<void> {
    try {
      const channels = await this.databaseService.channel.findMany({
        where: {
          communityId,
          type: ChannelType.VOICE,
          ...(scope.channelIds ? { id: { in: scope.channelIds } } : {}),
        },
        select: { id: true },
      });
      for (const { id: channelId } of channels) {
        const [presence, participants] = await Promise.all([
          this.voicePresenceService.getChannelPresence(channelId),
          this.livekitService.listParticipantIdentities(channelId),
        ]);
        let connected = [
          ...new Set([...presence.map((p) => p.id), ...participants]),
        ];
        if (scope.userIds) {
          const wanted = new Set(scope.userIds);
          connected = connected.filter((id) => wanted.has(id));
        }
        if (connected.length === 0) continue;

        const members = await this.databaseService.membership.findMany({
          where: { communityId, userId: { in: connected } },
          select: { userId: true },
        });
        await Promise.allSettled(
          members.map(({ userId }) => this.resyncVoiceGrant(channelId, userId)),
        );
      }
    } catch (error) {
      this.logger.error(
        `Failed to re-apply voice grants in community ${communityId}`,
        error,
      );
    }
  }

  private async resyncVoiceGrant(
    channelId: string,
    userId: string,
  ): Promise<void> {
    try {
      const caps = await this.channelAccessService.channelCapabilities(
        userId,
        channelId,
      );
      if (!caps?.connect) {
        await Promise.allSettled([
          this.livekitService.removeParticipant(channelId, userId),
          this.voicePresenceService.leaveVoiceChannel(channelId, userId),
        ]);
        this.logger.log(
          `Removed ${userId} from voice channel ${channelId}: no longer allowed to join`,
        );
        return;
      }
      await this.livekitService.updatePublishPermissions(
        channelId,
        userId,
        publishGrantFor(
          caps,
          await this.voicePresenceService.isServerMuted(channelId, userId),
        ),
      );
    } catch (error) {
      this.logger.warn(
        `Could not re-apply the voice grant of ${userId} in ${channelId}: ${
          error instanceof Error ? error.message : String(error)
        }`,
      );
    }
  }

  @OnEvent(RoomEvents.CHANNEL_DELETED)
  async onChannelDeleted({
    channelId,
    type,
  }: ChannelDeletedEvent): Promise<void> {
    const isVoice = type === ChannelType.VOICE;
    // A deleted voice channel's call must end too. Presence goes first, while
    // the channel's sockets can still receive the usual leave events.
    if (isVoice) await this.clearVoicePresence(channelId);
    // Remove all sockets from the deleted channel's room
    this.websocketService.removeSocketsFromRoom(
      RoomName.channel(channelId),
      RoomName.channel(channelId),
    );
    this.logger.debug(`All sockets removed from deleted channel ${channelId}`);
    // Last, since it can take until its timeout.
    if (isVoice) {
      try {
        await this.livekitService.deleteRoom(channelId);
      } catch (error) {
        this.logger.error(
          `Failed to close LiveKit room for deleted channel ${channelId}`,
          error,
        );
      }
    }
  }

  private async clearVoicePresence(channelId: string): Promise<void> {
    try {
      const users =
        await this.voicePresenceService.getChannelPresence(channelId);
      await Promise.allSettled(
        (users ?? []).map((user) =>
          this.voicePresenceService.leaveVoiceChannel(channelId, user.id),
        ),
      );
    } catch (error) {
      this.logger.error(
        `Failed to clear voice presence for deleted channel ${channelId}`,
        error,
      );
    }
  }

  // =========================================================================
  // Private Channel Membership
  // =========================================================================

  @OnEvent(RoomEvents.CHANNEL_MEMBERSHIP_CREATED)
  async onChannelMembershipCreated({
    userId,
    channelId,
    communityId,
  }: ChannelMembershipCreatedEvent): Promise<void> {
    this.websocketService.joinSocketsToRoom(
      RoomName.user(userId),
      RoomName.channel(channelId),
    );
    // Check again after the join: a removal or a hide that committed
    // meanwhile did its resync before this join. A change that commits after
    // this check does its own resync. Fails closed.
    let canView = false;
    try {
      canView = await this.channelAccessService.canViewChannel(
        userId,
        channelId,
      );
    } catch (error) {
      this.logger.error(
        `Failed to check access of ${userId} to channel ${channelId}`,
        error,
      );
    }
    if (!canView) {
      this.websocketService.removeSocketsFromRoom(
        RoomName.user(userId),
        RoomName.channel(channelId),
      );
      return;
    }
    // Tell the user's own sessions: the channel was not in their list before.
    this.websocketService.sendToRoom(
      RoomName.user(userId),
      ServerEvents.PRIVATE_CHANNEL_ADDED,
      { communityId, channelId },
    );
    this.announceViewersChanged(channelId, communityId);
    this.logger.debug(
      `User ${userId} joined private channel room ${channelId}`,
    );
  }

  @OnEvent(RoomEvents.CHANNEL_MEMBERSHIP_REMOVED)
  async onChannelMembershipRemoved({
    userId,
    channelId,
    communityId,
  }: ChannelMembershipRemovedEvent): Promise<void> {
    // Off the list doesn't always mean out of sight (the instance owner, a
    // role allow of READ_CHANNEL): only someone who really lost view leaves
    // the room and the call. If that can't be checked, they leave too (with
    // access they can rejoin).
    let canView = false;
    try {
      canView = await this.channelAccessService.canViewChannel(
        userId,
        channelId,
      );
    } catch (error) {
      this.logger.error(
        `Failed to check access of ${userId} to channel ${channelId}`,
        error,
      );
    }
    // Before announceViewersChanged: that goes to the channel room
    if (!canView) {
      this.websocketService.removeSocketsFromRoom(
        RoomName.user(userId),
        RoomName.channel(channelId),
      );
    }
    // Someone who still sees it must keep it (and a call in it)
    this.websocketService.sendToRoom(
      RoomName.user(userId),
      canView
        ? ServerEvents.CHANNEL_PERMISSIONS_UPDATED
        : ServerEvents.PRIVATE_CHANNEL_REMOVED,
      { communityId, channelId },
    );
    this.announceViewersChanged(channelId, communityId);
    this.logger.debug(`User ${userId} off private channel ${channelId}`);
    if (!canView) await this.removeFromVoiceChannel(channelId, [userId]);
  }

  /** Tells the channel's viewers to refetch who else can see it. */
  private announceViewersChanged(channelId: string, communityId: string): void {
    this.websocketService.sendToRoom(
      RoomName.channel(channelId),
      ServerEvents.CHANNEL_PERMISSIONS_UPDATED,
      { communityId, channelId },
    );
  }

  // =========================================================================
  // Direct Message Groups
  // =========================================================================

  @OnEvent(RoomEvents.DM_GROUP_CREATED)
  onDmGroupCreated({ groupId, memberIds }: DmGroupCreatedEvent): void {
    for (const userId of memberIds) {
      this.websocketService.joinSocketsToRoom(
        RoomName.user(userId),
        RoomName.dmGroup(groupId),
      );
    }
    // Every member's own sessions, so the group shows up before its first
    // message does.
    this.sendToUsers(memberIds, ServerEvents.DM_GROUP_CREATED, {
      groupId,
      memberIds,
    });
    this.logger.debug(
      `${memberIds.length} members joined DM group room ${groupId}`,
    );
  }

  @OnEvent(RoomEvents.DM_GROUP_MEMBER_ADDED)
  async onDmGroupMemberAdded({
    groupId,
    userIds,
  }: DmGroupMemberAddedEvent): Promise<void> {
    for (const userId of userIds) {
      // The new member's sockets join the room the way the first members'
      // did, so they receive the group's messages from now on.
      this.websocketService.joinSocketsToRoom(
        RoomName.user(userId),
        RoomName.dmGroup(groupId),
      );
    }
    // The added users hear it too: the group is new to them, not to the rest.
    this.sendToUsers(
      [...userIds, ...(await this.dmGroupMemberIds(groupId))],
      ServerEvents.DM_GROUP_MEMBER_ADDED,
      { groupId, userIds },
    );
    this.logger.debug(
      `${userIds.length} members added to DM group room ${groupId}`,
    );
  }

  @OnEvent(RoomEvents.DM_GROUP_MEMBER_LEFT)
  async onDmGroupMemberLeft({
    groupId,
    userId,
  }: DmGroupMemberLeftEvent): Promise<void> {
    this.websocketService.removeSocketsFromRoom(
      RoomName.user(userId),
      RoomName.dmGroup(groupId),
    );
    // The remaining members lose a row; the leaver loses the group. Both are
    // told on their personal rooms, which they never left.
    this.sendToUsers(
      [userId, ...(await this.dmGroupMemberIds(groupId))],
      ServerEvents.DM_GROUP_MEMBER_LEFT,
      { groupId, userId },
    );
    this.logger.debug(`User ${userId} left DM group room ${groupId}`);

    // Leaving the group ends their part in its call too. Errors are logged,
    // never thrown (the membership is already gone).
    await Promise.allSettled([
      this.livekitService.removeParticipant(groupId, userId),
      this.voicePresenceService.leaveDmVoice(groupId, userId),
    ]);
  }

  /** The current members of a DM group, for choosing who hears about it. */
  private async dmGroupMemberIds(groupId: string): Promise<string[]> {
    const members =
      await this.databaseService.directMessageGroupMember.findMany({
        where: { groupId },
        select: { userId: true },
      });
    return members.map((member) => member.userId);
  }

  // =========================================================================
  // Friends
  // =========================================================================

  /**
   * Only the two people in a friendship ever hear about it, each on their own
   * personal room: a request (or its end) is between them, not their
   * communities. Both always hear, the one who acted included, so that
   * person's other devices stay in step.
   */
  @OnEvent(RoomEvents.FRIEND_REQUEST_SENT)
  onFriendRequestSent(event: FriendshipChangedEvent): void {
    this.sendToUsers(
      friendshipRecipients(event),
      ServerEvents.FRIEND_REQUEST_SENT,
      friendshipPayload(event),
    );
  }

  @OnEvent(RoomEvents.FRIEND_REQUEST_ACCEPTED)
  onFriendRequestAccepted(event: FriendshipChangedEvent): void {
    this.sendToUsers(
      friendshipRecipients(event),
      ServerEvents.FRIEND_REQUEST_ACCEPTED,
      friendshipPayload(event),
    );
  }

  @OnEvent(RoomEvents.FRIEND_REQUEST_DECLINED)
  onFriendRequestDeclined(event: FriendshipChangedEvent): void {
    this.sendToUsers(
      friendshipRecipients(event),
      ServerEvents.FRIEND_REQUEST_DECLINED,
      friendshipPayload(event),
    );
  }

  @OnEvent(RoomEvents.FRIEND_REQUEST_CANCELLED)
  onFriendRequestCancelled(event: FriendshipChangedEvent): void {
    this.sendToUsers(
      friendshipRecipients(event),
      ServerEvents.FRIEND_REQUEST_CANCELLED,
      friendshipPayload(event),
    );
  }

  @OnEvent(RoomEvents.FRIEND_REMOVED)
  onFriendRemoved(event: FriendshipChangedEvent): void {
    this.sendToUsers(
      friendshipRecipients(event),
      ServerEvents.FRIEND_REMOVED,
      friendshipPayload(event),
    );
  }

  @OnEvent(RoomEvents.USER_BLOCKS_CHANGED)
  onUserBlocksChanged({
    blockerId,
    blockedUserId,
    blocked,
  }: UserBlocksChangedEvent): void {
    // The blocker's own room only, never the other user's: being blocked is not announced.
    this.websocketService.sendToRoom(
      RoomName.user(blockerId),
      ServerEvents.USER_BLOCKS_CHANGED,
      { blockedUserId, blocked },
    );
  }

  // =========================================================================
  // Alias Groups
  // =========================================================================

  @OnEvent(RoomEvents.ALIAS_GROUP_CREATED)
  onAliasGroupCreated({
    aliasGroupId,
    memberIds,
    communityId,
  }: AliasGroupCreatedEvent): void {
    for (const userId of memberIds) {
      this.websocketService.joinSocketsToRoom(
        RoomName.user(userId),
        RoomName.aliasGroup(aliasGroupId),
      );
    }
    this.websocketService.sendToRoom(
      RoomName.community(communityId),
      ServerEvents.ALIAS_GROUP_CREATED,
      { communityId, groupId: aliasGroupId },
    );
    this.logger.debug(
      `${memberIds.length} members joined alias group room ${aliasGroupId}`,
    );
  }

  @OnEvent(RoomEvents.ALIAS_GROUP_UPDATED)
  onAliasGroupUpdated({
    aliasGroupId,
    communityId,
  }: AliasGroupUpdatedEvent): void {
    this.websocketService.sendToRoom(
      RoomName.community(communityId),
      ServerEvents.ALIAS_GROUP_UPDATED,
      { communityId, groupId: aliasGroupId },
    );
    this.logger.debug(`Alias group ${aliasGroupId} updated`);
  }

  @OnEvent(RoomEvents.ALIAS_GROUP_MEMBER_ADDED)
  onAliasGroupMemberAdded({
    aliasGroupId,
    userId,
    communityId,
  }: AliasGroupMemberAddedEvent): void {
    this.websocketService.joinSocketsToRoom(
      RoomName.user(userId),
      RoomName.aliasGroup(aliasGroupId),
    );
    this.websocketService.sendToRoom(
      RoomName.community(communityId),
      ServerEvents.ALIAS_GROUP_MEMBERS_UPDATED,
      { communityId, groupId: aliasGroupId },
    );
    this.logger.debug(`User ${userId} joined alias group room ${aliasGroupId}`);
  }

  @OnEvent(RoomEvents.ALIAS_GROUP_MEMBER_REMOVED)
  onAliasGroupMemberRemoved({
    aliasGroupId,
    userId,
    communityId,
  }: AliasGroupMemberRemovedEvent): void {
    this.websocketService.removeSocketsFromRoom(
      RoomName.user(userId),
      RoomName.aliasGroup(aliasGroupId),
    );
    this.websocketService.sendToRoom(
      RoomName.community(communityId),
      ServerEvents.ALIAS_GROUP_MEMBERS_UPDATED,
      { communityId, groupId: aliasGroupId },
    );
    this.logger.debug(`User ${userId} left alias group room ${aliasGroupId}`);
  }

  @OnEvent(RoomEvents.ALIAS_GROUP_DELETED)
  onAliasGroupDeleted({
    aliasGroupId,
    memberIds,
    communityId,
  }: AliasGroupDeletedEvent): void {
    for (const userId of memberIds) {
      this.websocketService.removeSocketsFromRoom(
        RoomName.user(userId),
        RoomName.aliasGroup(aliasGroupId),
      );
    }
    this.websocketService.sendToRoom(
      RoomName.community(communityId),
      ServerEvents.ALIAS_GROUP_DELETED,
      { communityId, groupId: aliasGroupId },
    );
    this.logger.debug(
      `${memberIds.length} members removed from deleted alias group room ${aliasGroupId}`,
    );
  }

  @OnEvent(RoomEvents.ALIAS_GROUP_MEMBERS_UPDATED)
  onAliasGroupMembersUpdated({
    aliasGroupId,
    addedUserIds,
    removedUserIds,
    communityId,
  }: AliasGroupMembersUpdatedEvent): void {
    for (const userId of addedUserIds) {
      this.websocketService.joinSocketsToRoom(
        RoomName.user(userId),
        RoomName.aliasGroup(aliasGroupId),
      );
    }
    for (const userId of removedUserIds) {
      this.websocketService.removeSocketsFromRoom(
        RoomName.user(userId),
        RoomName.aliasGroup(aliasGroupId),
      );
    }
    this.websocketService.sendToRoom(
      RoomName.community(communityId),
      ServerEvents.ALIAS_GROUP_MEMBERS_UPDATED,
      { communityId, groupId: aliasGroupId },
    );
    this.logger.debug(
      `Alias group ${aliasGroupId} updated: +${addedUserIds.length} -${removedUserIds.length} members`,
    );
  }

  // =========================================================================
  // Community Assets (custom emoji, soundboard, webhooks)
  // =========================================================================

  @OnEvent(RoomEvents.CUSTOM_EMOJI_CREATED)
  onCustomEmojiCreated({
    communityId,
    emojiId,
  }: CustomEmojiChangedEvent): void {
    this.websocketService.sendToRoom(
      RoomName.community(communityId),
      ServerEvents.CUSTOM_EMOJI_CREATED,
      { communityId, emojiId },
    );
  }

  @OnEvent(RoomEvents.CUSTOM_EMOJI_DELETED)
  onCustomEmojiDeleted({
    communityId,
    emojiId,
  }: CustomEmojiChangedEvent): void {
    this.websocketService.sendToRoom(
      RoomName.community(communityId),
      ServerEvents.CUSTOM_EMOJI_DELETED,
      { communityId, emojiId },
    );
  }

  @OnEvent(RoomEvents.SOUNDBOARD_SOUND_CREATED)
  onSoundboardSoundCreated({
    communityId,
    soundId,
  }: SoundboardSoundChangedEvent): void {
    this.websocketService.sendToRoom(
      RoomName.community(communityId),
      ServerEvents.SOUNDBOARD_SOUND_CREATED,
      { communityId, soundId },
    );
  }

  @OnEvent(RoomEvents.SOUNDBOARD_SOUND_DELETED)
  onSoundboardSoundDeleted({
    communityId,
    soundId,
  }: SoundboardSoundChangedEvent): void {
    this.websocketService.sendToRoom(
      RoomName.community(communityId),
      ServerEvents.SOUNDBOARD_SOUND_DELETED,
      { communityId, soundId },
    );
  }

  // The whole channel room, like voice presence: clients outside the call
  // ignore it, and a lapsed presence key must not silence a listener
  @OnEvent(RoomEvents.SOUNDBOARD_SOUND_PLAYED)
  onSoundboardSoundPlayed(event: SoundboardSoundPlayedEvent): void {
    this.websocketService.sendToRoom(
      RoomName.channel(event.channelId),
      ServerEvents.SOUNDBOARD_SOUND_PLAYED,
      event,
    );
  }

  @OnEvent(RoomEvents.SOUNDBOARD_SOUND_STOPPED)
  onSoundboardSoundStopped(event: SoundboardSoundStoppedEvent): void {
    this.websocketService.sendToRoom(
      RoomName.channel(event.channelId),
      ServerEvents.SOUNDBOARD_SOUND_STOPPED,
      event,
    );
  }

  // Only the person who changed it: their other devices refresh the choice
  @OnEvent(RoomEvents.ENTRANCE_SOUND_UPDATED)
  onEntranceSoundUpdated({
    userId,
    communityId,
    soundId,
    soundDeleted,
  }: EntranceSoundUpdatedEvent): void {
    this.websocketService.sendToRoom(
      RoomName.user(userId),
      ServerEvents.ENTRANCE_SOUND_UPDATED,
      { communityId, soundId, soundDeleted },
    );
  }

  /**
   * Webhooks carry no secret here: ids only, never the token or URL. Sent to
   * the channel room, so only members who can see the channel hear of it (a
   * private channel's existence must not reach the whole community).
   */
  @OnEvent(RoomEvents.WEBHOOK_CREATED)
  onWebhookCreated({
    communityId,
    channelId,
    webhookId,
  }: WebhookChangedEvent): void {
    this.websocketService.sendToRoom(
      RoomName.channel(channelId),
      ServerEvents.WEBHOOK_CREATED,
      { communityId, channelId, webhookId },
    );
  }

  @OnEvent(RoomEvents.WEBHOOK_DELETED)
  onWebhookDeleted({
    communityId,
    channelId,
    webhookId,
  }: WebhookChangedEvent): void {
    this.websocketService.sendToRoom(
      RoomName.channel(channelId),
      ServerEvents.WEBHOOK_DELETED,
      { communityId, channelId, webhookId },
    );
  }

  // =========================================================================
  // Community Lifecycle
  // =========================================================================

  @OnEvent(RoomEvents.COMMUNITY_UPDATED)
  onCommunityUpdated(event: CommunityUpdatedEvent): void {
    this.websocketService.sendToRoom(
      RoomName.community(event.communityId),
      ServerEvents.COMMUNITY_UPDATED,
      event,
    );
    this.logger.debug(`Community ${event.communityId} updated`);
  }

  @OnEvent(RoomEvents.COMMUNITY_DELETED)
  onCommunityDeleted({ communityId }: CommunityDeletedEvent): void {
    this.websocketService.sendToRoom(
      RoomName.community(communityId),
      ServerEvents.COMMUNITY_DELETED,
      { communityId },
    );
    this.logger.debug(`Community ${communityId} deleted`);
  }

  // =========================================================================
  // Roles
  // =========================================================================

  @OnEvent(RoomEvents.ROLE_CREATED)
  onRoleCreated(event: RoleCreatedEvent): void {
    this.websocketService.sendToRoom(
      RoomName.community(event.communityId),
      ServerEvents.ROLE_CREATED,
      event,
    );
    this.logger.debug(
      `Role "${event.roleName}" created in community ${event.communityId}`,
    );
  }

  @OnEvent(RoomEvents.ROLE_UPDATED)
  async onRoleUpdated(event: RoleUpdatedEvent): Promise<void> {
    this.websocketService.sendToRoom(
      RoomName.community(event.communityId),
      ServerEvents.ROLE_UPDATED,
      event,
    );
    this.logger.debug(
      `Role ${event.roleId} updated in community ${event.communityId}`,
    );
    // What they may publish in calls, or whether they may stay
    await this.resyncCommunityVoiceGrants(event.communityId);
  }

  @OnEvent(RoomEvents.ROLE_DELETED)
  async onRoleDeleted(event: RoleDeletedEvent): Promise<void> {
    this.websocketService.sendToRoom(
      RoomName.community(event.communityId),
      ServerEvents.ROLE_DELETED,
      event,
    );
    this.logger.debug(
      `Role ${event.roleId} deleted from community ${event.communityId}`,
    );
    // What they may publish in calls, or whether they may stay
    await this.resyncCommunityVoiceGrants(event.communityId);
  }

  @OnEvent(RoomEvents.ROLE_ASSIGNED)
  async onRoleAssigned({ joined, ...event }: RoleAssignedEvent): Promise<void> {
    this.websocketService.sendToRoom(
      RoomName.community(event.communityId),
      ServerEvents.ROLE_ASSIGNED,
      event,
    );
    this.logger.debug(
      `User ${event.userId} assigned role ${event.roleId} in community ${event.communityId}`,
    );
    // Joining syncs the rooms itself, and changed nothing the person saw
    if (!joined) {
      await this.syncUserChannelRooms(
        event.communityId,
        event.userId,
        event.roleId,
        true,
      );
    }
    // What they may publish in calls, or whether they may stay
    await this.resyncVoiceGrants(event.communityId, {
      userIds: [event.userId],
    });
  }

  @OnEvent(RoomEvents.ROLE_UNASSIGNED)
  async onRoleUnassigned(event: RoleUnassignedEvent): Promise<void> {
    this.websocketService.sendToRoom(
      RoomName.community(event.communityId),
      ServerEvents.ROLE_UNASSIGNED,
      event,
    );
    this.logger.debug(
      `User ${event.userId} unassigned role ${event.roleId} in community ${event.communityId}`,
    );
    await this.syncUserChannelRooms(
      event.communityId,
      event.userId,
      event.roleId,
      false,
    );
    // What they may publish in calls, or whether they may stay
    await this.resyncVoiceGrants(event.communityId, {
      userIds: [event.userId],
    });
  }

  @OnEvent(RoomEvents.INSTANCE_ROLES_UPDATED)
  onInstanceRolesUpdated({ userId, roleId }: InstanceRolesUpdatedEvent): void {
    // Personal room only: the user's own sessions re-read what they may do
    // (create a community, open Admin) without a restart.
    this.websocketService.sendToRoom(
      RoomName.user(userId),
      ServerEvents.INSTANCE_ROLES_UPDATED,
      { userId, roleId },
    );
    this.logger.debug(
      `User ${userId} told their instance roles changed (role ${roleId})`,
    );
  }

  // =========================================================================
  // User Profile
  // =========================================================================

  @OnEvent(RoomEvents.USER_PROFILE_UPDATED)
  async onUserProfileUpdated(event: UserProfileUpdatedEvent): Promise<void> {
    // Notify the user's own sessions
    this.websocketService.sendToRoom(
      RoomName.user(event.userId),
      ServerEvents.USER_PROFILE_UPDATED,
      event,
    );

    // Broadcast to all communities the user belongs to so other members
    // can invalidate cached user data (avatars, display names, etc.)
    const memberships = await this.databaseService.membership.findMany({
      where: { userId: event.userId },
      select: { communityId: true },
    });

    for (const { communityId } of memberships) {
      this.websocketService.sendToRoom(
        RoomName.community(communityId),
        ServerEvents.USER_PROFILE_UPDATED,
        event,
      );
    }

    this.logger.debug(`User ${event.userId} profile updated`);
  }

  /** Send one event to each user's personal room, once per user. */
  private sendToUsers<E extends keyof ServerToClientEvents>(
    userIds: string[],
    event: E,
    ...args: Parameters<ServerToClientEvents[E]>
  ): void {
    for (const userId of new Set(userIds)) {
      this.websocketService.sendToRoom(RoomName.user(userId), event, ...args);
    }
  }
}
