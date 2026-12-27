import { ApiProperty, ApiPropertyOptional } from '@nestjs/swagger';
import { NotificationType } from '@prisma/client';
import { IsBoolean, IsOptional } from 'class-validator';
import { ChannelDto } from '@/channels/dto/channel-response.dto';
import {
  NotificationTypeValues,
  PresenceStatusValues,
  type PresenceStatus,
  NotificationLevelValues,
} from '@/common/enums/swagger-enums';
import {
  NotificationAuthorDto,
  NotificationMessageDto,
} from '@/notifications/dto/notification-response.dto';
import { VoicePresenceUserDto } from '@/voice-presence/dto/voice-presence-response.dto';

/** Payloads of the socket events outside messaging, in the same document as REST. */

const SESSION_TERMINATED_REASONS = [
  'TOKEN_EXPIRED',
  'LOGGED_OUT',
  'SESSION_REVOKED',
  'PASSWORD_CHANGED',
  'ACCOUNT_BANNED',
  'ACCOUNT_DELETED',
] as const;
export type SessionTerminatedReasonValue =
  (typeof SESSION_TERMINATED_REASONS)[number];

export class TokenExpiringPayloadDto {
  /** When the socket's current access token expires. */
  @ApiProperty({ type: String, format: 'date-time' })
  expiresAt: string;
}

export class SessionTerminatedPayloadDto {
  /**
   * Why the server ended the session, right before it disconnects the socket.
   * TOKEN_EXPIRED: a refreshed token is enough to reconnect. LOGGED_OUT,
   * SESSION_REVOKED, PASSWORD_CHANGED: refreshing fails unless the client holds
   * another valid session. ACCOUNT_BANNED, ACCOUNT_DELETED: the account can no
   * longer sign in.
   */
  @ApiProperty({
    enum: SESSION_TERMINATED_REASONS,
    enumName: 'SessionTerminatedReason',
  })
  reason: SessionTerminatedReasonValue;
}

export class DesktopSignInPayloadDto {
  /** Where the other device signed in from, as the server saw it. */
  @ApiProperty({ type: String, nullable: true })
  ipAddress: string | null;

  /** When the other device signed in. */
  @ApiProperty({ type: String, format: 'date-time' })
  signedInAt: string;

  /**
   * What happened: `link`, a sign-in provider was connected to the account;
   * `signIn` or absent, another device signed in.
   */
  @ApiPropertyOptional({ enum: ['signIn', 'link'] })
  kind?: 'signIn' | 'link';
}

/** The acknowledgement of SUBSCRIBE_ALL, sent once the socket is in its rooms. */
export class SubscribeAllResultDto {
  /**
   * False when joining failed part way: some rooms are missing, so the client
   * asks again.
   */
  ok: boolean;
}

/** The acknowledgement of REAUTHENTICATE. */
export class ReauthenticateResultDto {
  ok: boolean;
  /** Set when ok: when the new access token expires. */
  @ApiPropertyOptional({ type: String, format: 'date-time' })
  expiresAt?: string;
  /** Set when not ok. */
  @ApiPropertyOptional({
    enum: ['AUTH_FAILED'],
    enumName: 'ReauthenticateError',
  })
  error?: 'AUTH_FAILED';
}

export class ReadReceiptUpdatedPayloadDto {
  channelId: string | null;
  directMessageGroupId: string | null;
  lastReadMessageId: string;
  @ApiProperty({ type: String, format: 'date-time' })
  lastReadAt: string;
  /** The reader's details are set on the DM room broadcast, not on self-sync. */
  @ApiPropertyOptional()
  userId?: string;
  @ApiPropertyOptional()
  username?: string;
  @ApiPropertyOptional({ type: String, nullable: true })
  displayName?: string | null;
  @ApiPropertyOptional({ type: String, nullable: true })
  avatarUrl?: string | null;
}

export class NewNotificationPayloadDto {
  notificationId: string;
  @ApiProperty({ enum: NotificationTypeValues, enumName: 'NotificationType' })
  type: NotificationType;
  messageId: string | null;
  channelId: string | null;
  communityId: string | null;
  channelName: string | null;
  directMessageGroupId: string | null;
  /** Set for a thread reply's notification. */
  @ApiPropertyOptional({ type: String, nullable: true })
  parentMessageId?: string | null;
  authorId: string;
  @ApiProperty({ type: NotificationAuthorDto, nullable: true })
  author: NotificationAuthorDto | null;
  @ApiProperty({ type: NotificationMessageDto, nullable: true })
  message: NotificationMessageDto | null;
  @ApiProperty({ type: String, format: 'date-time' })
  createdAt: string;
  read: boolean;
}

export class NotificationReadPayloadDto {
  notificationId: string;
}

/**
 * NOTIFICATIONS_READ: the notifications that were marked read in bulk, as the
 * scope they were read in. A client refetches the list and the badge.
 */
export class NotificationsReadPayloadDto {
  @ApiProperty({
    enum: ['all', 'channel', 'directMessage'],
    enumName: 'NotificationsReadScope',
  })
  scope: 'all' | 'channel' | 'directMessage';
  @ApiPropertyOptional()
  channelId?: string;
  @ApiPropertyOptional()
  directMessageGroupId?: string;
}

export class NotificationDismissedPayloadDto {
  notificationId: string;
}

/**
 * CHANNEL_NOTIFICATION_LEVEL_UPDATED: the channel's level after the change,
 * null when the override was cleared (the default level applies).
 */
export class ChannelNotificationLevelUpdatedPayloadDto {
  channelId: string;
  @ApiProperty({
    enum: NotificationLevelValues,
    enumName: 'NotificationLevel',
    nullable: true,
  })
  level: 'all' | 'mentions' | 'none' | null;
}

/**
 * USER_ONLINE (the user is online; `status` says whether idle) and USER_OFFLINE
 * (`status: 'offline'`). USER_ONLINE is sent again whenever the user moves
 * between online and idle, in either direction.
 *
 * `status` is optional in the schema so the type stays shared with USER_OFFLINE,
 * but the server always sends it.
 */
export class UserPresencePayloadDto {
  userId: string;
  @ApiPropertyOptional()
  username?: string;
  @ApiPropertyOptional({ type: String, nullable: true })
  displayName?: string | null;
  @ApiPropertyOptional({ type: String, nullable: true })
  avatarUrl?: string | null;
  @ApiPropertyOptional({
    enum: PresenceStatusValues,
    enumName: 'PresenceStatus',
    description:
      'online or idle on USER_ONLINE; offline on USER_OFFLINE. Always sent by the server.',
  })
  status?: PresenceStatus;
}

export class UserTypingPayloadDto {
  userId: string;
  @ApiPropertyOptional()
  channelId?: string;
  @ApiPropertyOptional()
  directMessageGroupId?: string;
  isTyping: boolean;
}

export class VoiceChannelUserJoinedPayloadDto {
  channelId: string;
  user: VoicePresenceUserDto;
}

export class VoiceChannelUserLeftPayloadDto {
  channelId: string;
  userId: string;
  user: VoicePresenceUserDto;
}

export class VoiceChannelUserUpdatedPayloadDto {
  channelId: string;
  userId: string;
  user: VoicePresenceUserDto;
}

/**
 * SOUNDBOARD_SOUND_PLAYED, and the answer to the play request. `event`: every
 * listener plays the file itself. `track`: the sender publishes it as a
 * LiveKit track, and nobody plays the file.
 */
export class SoundboardSoundPlayedPayloadDto {
  playId: string;
  channelId: string;
  communityId: string;
  userId: string;
  soundId: string;
  fileId: string;
  name: string;
  @ApiProperty({ type: String, nullable: true })
  emoji: string | null;
  @ApiProperty({ enum: ['event', 'track'] })
  carrier: 'event' | 'track';
  /** True for a member's entrance sound; sent only when true. */
  @ApiPropertyOptional({
    description: 'Set when the server plays it on a join, not a press.',
  })
  entrance?: boolean;
}

/**
 * SOUNDBOARD_SOUND_STOPPED: `userId` is who asked. Only their own play with
 * this `playId` may be stopped.
 */
export class SoundboardSoundStoppedPayloadDto {
  playId: string;
  channelId: string;
  userId: string;
}

/** DM_GROUP_CREATED: every member of the new group. */
export class DmGroupCreatedPayloadDto {
  groupId: string;
  @ApiProperty({ type: [String] })
  memberIds: string[];
}

/** DM_GROUP_MEMBER_ADDED: the group and the users who joined it. */
export class DmGroupMemberAddedPayloadDto {
  groupId: string;
  @ApiProperty({ type: [String] })
  userIds: string[];
}

export class DmGroupMemberLeftPayloadDto {
  groupId: string;
  userId: string;
}

export class DmVoiceCallStarterDto {
  id: string;
  username: string;
  @ApiPropertyOptional({ type: String, nullable: true })
  displayName?: string | null;
  @ApiPropertyOptional({ type: String, nullable: true })
  avatarUrl?: string | null;
}

export class DmVoiceCallStartedPayloadDto {
  dmGroupId: string;
  startedBy: string;
  starter: DmVoiceCallStarterDto;
  /**
   * When the call started (epoch ms): the same value the ring push carries,
   * so a device can tell a late copy of one call from a new call. Absent
   * from older servers.
   */
  @ApiPropertyOptional({ type: Number })
  startedAt?: number;
}

export class DmVoiceUserJoinedPayloadDto {
  dmGroupId: string;
  user: VoicePresenceUserDto;
}

export class DmVoiceUserUpdatedPayloadDto {
  dmGroupId: string;
  userId: string;
  user: VoicePresenceUserDto;
}

export class DmVoiceUserLeftPayloadDto {
  dmGroupId: string;
  userId: string;
  user: VoicePresenceUserDto;
}

export class DmVoiceCallDeclinedPayloadDto {
  dmGroupId: string;
  userId: string;
  /** True for a group DM, false for a 1:1 DM: a 1:1 decline ends the call. */
  isGroup: boolean;
}

export class DmVoiceCallEndedPayloadDto {
  dmGroupId: string;
}

export class ReplayBufferStoppedPayloadDto {
  sessionId: string;
  egressId: string;
  channelId: string;
}

export class ReplayBufferFailedPayloadDto {
  sessionId: string;
  egressId: string;
  channelId: string;
  error: string;
}

export class EgressSegmentsReadyPayloadDto {
  sessionId: string;
  channelId: string;
}

/** A clip from replay/capture-async is ready (the same fields as the synchronous capture's answer). */
export class ReplayClipReadyPayloadDto {
  jobId: string;
  clipId: string;
  fileId: string;
  durationSeconds: number;
  requestedDurationSeconds: number;
  sizeBytes: number;
  downloadUrl: string;
  @ApiProperty({ type: String, nullable: true })
  messageId: string | null;
}

/** A clip from replay/capture-async could not be made. */
export class ReplayClipFailedPayloadDto {
  jobId: string;
  error: string;
  /** The clip, when it was saved to the library but not posted */
  clipId?: string;
}

export class ChannelsReorderedPayloadDto {
  communityId: string;
  channels: ChannelDto[];
}

export class ChannelCreatedPayloadDto {
  communityId: string;
  channel: ChannelDto;
}

export class ChannelUpdatedPayloadDto {
  communityId: string;
  channel: ChannelDto;
}

export class ChannelPermissionsUpdatedPayloadDto {
  communityId: string;
  channelId: string;
}

export class ChannelDeletedPayloadDto {
  communityId: string;
  channelId: string;
}

export class UserBannedPayloadDto {
  communityId: string;
  userId: string;
  /**
   * Who acted: sent only to the target (the community room gets the event
   * without it; the moderation log has it for those who may read it).
   */
  @ApiPropertyOptional()
  moderatorId?: string;
  @ApiPropertyOptional()
  reason?: string;
  @ApiPropertyOptional({ type: String, format: 'date-time' })
  expiresAt?: string;
}

export class UserUnbannedPayloadDto {
  communityId: string;
  userId: string;
  /**
   * Who acted: sent only to the target (the community room gets the event
   * without it; the moderation log has it for those who may read it).
   */
  @ApiPropertyOptional()
  moderatorId?: string;
}

export class UserKickedPayloadDto {
  communityId: string;
  userId: string;
  /**
   * Who acted: sent only to the target (the community room gets the event
   * without it; the moderation log has it for those who may read it).
   */
  @ApiPropertyOptional()
  moderatorId?: string;
  @ApiPropertyOptional()
  reason?: string;
}

export class UserTimedOutPayloadDto {
  communityId: string;
  userId: string;
  /**
   * Who acted: sent only to the target (the community room gets the event
   * without it; the moderation log has it for those who may read it).
   */
  @ApiPropertyOptional()
  moderatorId?: string;
  @ApiPropertyOptional()
  reason?: string;
  @ApiProperty({ type: 'integer' })
  durationSeconds: number;
  @ApiProperty({ type: String, format: 'date-time' })
  expiresAt: string;
}

export class TimeoutRemovedPayloadDto {
  communityId: string;
  userId: string;
  /**
   * Who acted: sent only to the target (the community room gets the event
   * without it; the moderation log has it for those who may read it).
   */
  @ApiPropertyOptional()
  moderatorId?: string;
  @ApiPropertyOptional()
  reason?: string;
  /**
   * Set when the timeout ran out by itself, rather than being lifted by a
   * moderator. Clients refetch the same state either way.
   */
  @ApiPropertyOptional()
  expired?: boolean;
}

export class MemberAddedToCommunityPayloadDto {
  communityId: string;
  userId: string;
}

/** MEMBER_LEFT_COMMUNITY: the user left on their own; sent to their own sessions. */
export class MemberLeftCommunityPayloadDto {
  communityId: string;
  userId: string;
}

/** FRIEND_REQUEST_* and FRIEND_REMOVED: the friendship and the two users. */
export class FriendshipPayloadDto {
  friendshipId: string;
  /** The request's sender (one of the two friends once accepted). */
  userAId: string;
  /** The request's receiver. */
  userBId: string;
}

/** FRIEND_REQUEST_NOTIFY: who is asking. */
export class FriendRequestNotifyPayloadDto {
  friendshipId: string;
  sender: NotificationAuthorDto;
  /** ISO 8601 */
  sentAt: string;
}

export class CommunityUpdatedPayloadDto {
  communityId: string;
  name: string;
  description: string | null;
  avatar: string | null;
  banner: string | null;
}

export class CommunityDeletedPayloadDto {
  communityId: string;
}

export class RoleCreatedPayloadDto {
  communityId: string;
  roleId: string;
  roleName: string;
}

export class RoleUpdatedPayloadDto {
  communityId: string;
  roleId: string;
  roleName: string;
}

export class RoleDeletedPayloadDto {
  communityId: string;
  roleId: string;
}

export class RoleAssignedPayloadDto {
  communityId: string;
  userId: string;
  roleId: string;
  roleName: string;
}

export class RoleUnassignedPayloadDto {
  communityId: string;
  userId: string;
  roleId: string;
}

/**
 * USER_BLOCKS_CHANGED: the receiver blocked (`blocked: true`) or unblocked someone. Sent to the
 * blocker's own sessions only, never to the user blocked.
 */
export class UserBlocksChangedPayloadDto {
  blockedUserId: string;
  blocked: boolean;
}

/** INSTANCE_ROLES_UPDATED: the user and the instance role that changed. */
export class InstanceRolesUpdatedPayloadDto {
  userId: string;
  roleId: string;
}

/** PRIVATE_CHANNEL_ADDED and PRIVATE_CHANNEL_REMOVED. */
export class PrivateChannelMembershipPayloadDto {
  communityId: string;
  channelId: string;
}

/** CUSTOM_EMOJI_CREATED and CUSTOM_EMOJI_DELETED. */
export class CommunityEmojiPayloadDto {
  communityId: string;
  emojiId: string;
}

/** SOUNDBOARD_SOUND_CREATED and SOUNDBOARD_SOUND_DELETED. */
export class CommunitySoundPayloadDto {
  communityId: string;
  soundId: string;
}

/** ALIAS_GROUP_CREATED, _UPDATED, _DELETED and _MEMBERS_UPDATED. */
export class CommunityAliasGroupPayloadDto {
  communityId: string;
  groupId: string;
}

/** WEBHOOK_CREATED and WEBHOOK_DELETED. Never carries the token or URL. */
export class ChannelWebhookPayloadDto {
  communityId: string;
  channelId: string;
  webhookId: string;
}

export class UserProfileUpdatedPayloadDto {
  userId: string;
  displayName: string | null;
  avatarUrl: string | null;
  bannerUrl: string | null;
  bio: string | null;
}

/**
 * E2EE_DEVICE_WAITING and E2EE_DEVICE_ADDED: one of your own devices became
 * waiting for approval or was added to your list. Ids only, never keys.
 */
export class EeDevicePayloadDto {
  deviceId: string;
}

/**
 * E2EE_LIST_CHANGED: someone you share a DM with changed their device list.
 * Ids only, never keys or entries.
 */
export class EeListChangedPayloadDto {
  userId: string;
}

/** DM_ENCRYPTION_CHANGED: a DM has new on/off records. Ids only. */
export class DmEncryptionChangedPayloadDto {
  directMessageGroupId: string;
}

/** SEALED_REACTION_CHANGED: one person's encrypted reactions on one message. */
export class SealedReactionChangedPayloadDto {
  messageId: string;
  directMessageGroupId: string;
  userId: string;
  /** The stored reactions, base64url. */
  sealed: string;
  @ApiProperty({ type: 'integer' })
  revision: number;
}

/** PRESENCE_ONLINE: `idle` when the client is connecting while idle. */
export class PresenceOnlineDto {
  @ApiPropertyOptional()
  @IsOptional()
  @IsBoolean()
  idle?: boolean;
}
