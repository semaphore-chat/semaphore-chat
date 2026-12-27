/**
 * WebSocket Event Payload Types
 *
 * Shared payload type definitions for all WebSocket events.
 */

import type {
  ChannelCreatedPayloadDto,
  ChannelDeletedPayloadDto,
  ChannelPermissionsUpdatedPayloadDto,
  ChannelUpdatedPayloadDto,
  ChannelWebhookPayloadDto,
  ChannelsReorderedPayloadDto,
  CommunityAliasGroupPayloadDto,
  CommunityEmojiPayloadDto,
  CommunitySoundPayloadDto,
  CommunityDeletedPayloadDto,
  CommunityUpdatedPayloadDto,
  ChannelNotificationLevelUpdatedPayloadDto,
  DeleteMessagePayloadDto,
  DesktopSignInPayloadDto,
  EeDevicePayloadDto,
  EeListChangedPayloadDto,
  DmEncryptionChangedPayloadDto,
  SealedReactionChangedPayloadDto,
  DmGroupCreatedPayloadDto,
  DmGroupMemberAddedPayloadDto,
  DmGroupMemberLeftPayloadDto,
  DmVoiceCallStartedPayloadDto,
  DmVoiceCallDeclinedPayloadDto,
  DmVoiceCallEndedPayloadDto,
  DmVoiceUserJoinedPayloadDto,
  DmVoiceUserLeftPayloadDto,
  DmVoiceUserUpdatedPayloadDto,
  EgressSegmentsReadyPayloadDto,
  ReplayClipFailedPayloadDto,
  ReplayClipReadyPayloadDto,
  FriendshipPayloadDto,
  FriendRequestNotifyPayloadDto,
  InstanceRolesUpdatedPayloadDto,
  UserBlocksChangedPayloadDto,
  MemberAddedToCommunityPayloadDto,
  MemberLeftCommunityPayloadDto,
  MessagePinnedPayloadDto,
  MessageUnpinnedPayloadDto,
  NewMessagePayloadDto,
  NewThreadReplyPayloadDto,
  NotificationDismissedPayloadDto,
  NotificationsReadPayloadDto,
  ReactionAddedPayloadDto,
  ReactionRemovedPayloadDto,
  ReadReceiptUpdatedPayloadDto,
  ReauthenticateResultDto,
  ReplayBufferFailedPayloadDto,
  ReplayBufferStoppedPayloadDto,
  PrivateChannelMembershipPayloadDto,
  RoleAssignedPayloadDto,
  RoleCreatedPayloadDto,
  RoleDeletedPayloadDto,
  RoleUnassignedPayloadDto,
  RoleUpdatedPayloadDto,
  SessionTerminatedPayloadDto,
  SubscribeAllResultDto,
  ThreadReplyCountUpdatedPayloadDto,
  TimeoutRemovedPayloadDto,
  TokenExpiringPayloadDto,
  UpdateMessagePayloadDto,
  UserBannedPayloadDto,
  UserKickedPayloadDto,
  UserNotificationSettingsDto,
  UserPresencePayloadDto,
  UserProfileUpdatedPayloadDto,
  UserTimedOutPayloadDto,
  UserTypingPayloadDto,
  UserUnbannedPayloadDto,
  EntranceSoundDto,
  SoundboardSoundPlayedPayloadDto,
  SoundboardSoundStoppedPayloadDto,
  VoiceChannelUserJoinedPayloadDto,
  VoiceChannelUserLeftPayloadDto,
  VoiceChannelUserUpdatedPayloadDto,
  VoicePresenceUserDto,
} from '../generated';
import type { NewNotificationPayload, NotificationReadPayload } from '../types/notification.types';
import { ServerEvents } from '../events/server-events.enum';

// Re-export notification payloads for convenience
export type { NewNotificationPayload, NotificationReadPayload };

// =============================================================================
// Common Types
// =============================================================================

export type UserPresenceInfo = UserPresencePayloadDto;

export type VoicePresenceUser = VoicePresenceUserDto;

// =============================================================================
// Session Lifecycle Payloads
// =============================================================================

export type { SessionTerminatedReason } from '../generated';

export type DesktopSignInPayload = DesktopSignInPayloadDto;

export type SessionTerminatedPayload = SessionTerminatedPayloadDto;

export type TokenExpiringPayload = TokenExpiringPayloadDto;

export type ReauthenticateResult = ReauthenticateResultDto;

/** The answer to `subscribeAll`, sent once the socket is in its rooms. */
export type SubscribeAllResult = SubscribeAllResultDto;

// =============================================================================
// Acknowledgment & Error Payloads
// =============================================================================

// =============================================================================
// Message Payloads
// =============================================================================

export type NewMessagePayload = NewMessagePayloadDto;

export type UpdateMessagePayload = UpdateMessagePayloadDto;

export type DeleteMessagePayload = DeleteMessagePayloadDto;

// =============================================================================
// Reaction Payloads
// =============================================================================

export type ReactionAddedPayload = ReactionAddedPayloadDto;

export type ReactionRemovedPayload = ReactionRemovedPayloadDto;

// =============================================================================
// Read Receipt Payloads
// =============================================================================

export type ReadReceiptUpdatedPayload = ReadReceiptUpdatedPayloadDto;

// =============================================================================
// Presence & Typing Payloads
// =============================================================================

export type UserOnlinePayload = UserPresenceInfo;

export type UserOfflinePayload = UserPresenceInfo;

export type UserTypingPayload = UserTypingPayloadDto;

// =============================================================================
// Voice Channel Payloads
// =============================================================================

export type VoiceChannelUserJoinedPayload = VoiceChannelUserJoinedPayloadDto;

export type VoiceChannelUserLeftPayload = VoiceChannelUserLeftPayloadDto;

export type VoiceChannelUserUpdatedPayload = VoiceChannelUserUpdatedPayloadDto;

// =============================================================================
// Soundboard Payloads
// =============================================================================

export type SoundboardSoundPlayedPayload = SoundboardSoundPlayedPayloadDto;

export type SoundboardSoundStoppedPayload = SoundboardSoundStoppedPayloadDto;

/** The user's own entrance sound choice. */
export type EntranceSoundPayload = EntranceSoundDto;

// =============================================================================
// DM Voice Call Payloads
// =============================================================================

export type DmVoiceCallStartedPayload = DmVoiceCallStartedPayloadDto;

export type DmVoiceUserJoinedPayload = DmVoiceUserJoinedPayloadDto;

export type DmVoiceUserLeftPayload = DmVoiceUserLeftPayloadDto;

export type DmVoiceUserUpdatedPayload = DmVoiceUserUpdatedPayloadDto;

export type DmVoiceCallDeclinedPayload = DmVoiceCallDeclinedPayloadDto;

export type DmVoiceCallEndedPayload = DmVoiceCallEndedPayloadDto;


// =============================================================================
// Replay Buffer (Screen Recording) Payloads
// =============================================================================

export type ReplayBufferStoppedPayload = ReplayBufferStoppedPayloadDto;

export type ReplayBufferFailedPayload = ReplayBufferFailedPayloadDto;

// =============================================================================
// Channel Management Payloads
// =============================================================================

export type ChannelsReorderedPayload = ChannelsReorderedPayloadDto;

// =============================================================================
// Moderation Payloads
// =============================================================================

export type UserBannedPayload = UserBannedPayloadDto;

export type UserUnbannedPayload = UserUnbannedPayloadDto;

export type UserKickedPayload = UserKickedPayloadDto;

export type UserTimedOutPayload = UserTimedOutPayloadDto;

export type TimeoutRemovedPayload = TimeoutRemovedPayloadDto;

export type MessagePinnedPayload = MessagePinnedPayloadDto;

export type MessageUnpinnedPayload = MessageUnpinnedPayloadDto;

export type NewThreadReplyPayload = NewThreadReplyPayloadDto;



export type ThreadReplyCountUpdatedPayload = ThreadReplyCountUpdatedPayloadDto;

// =============================================================================
// Community Membership Payloads
// =============================================================================

export type MemberAddedToCommunityPayload = MemberAddedToCommunityPayloadDto;
export type MemberLeftCommunityPayload = MemberLeftCommunityPayloadDto;

// =============================================================================
// Friend Payloads
// =============================================================================

/** The friendship the change was made to, with the two users it connects. */
export type FriendshipPayload = FriendshipPayloadDto;

/** An incoming friend request the receiver should be alerted to. */
export type FriendRequestNotifyPayload = FriendRequestNotifyPayloadDto;

/** This user blocked or unblocked someone; sent to the blocker's own sessions only. */
export type UserBlocksChangedPayload = UserBlocksChangedPayloadDto;

// =============================================================================
// Direct Message Group Payloads
// =============================================================================

export type DmGroupCreatedPayload = DmGroupCreatedPayloadDto;

export type DmGroupMemberAddedPayload = DmGroupMemberAddedPayloadDto;

export type DmGroupMemberLeftPayload = DmGroupMemberLeftPayloadDto;

// =============================================================================
// Notification Read State Payloads
// =============================================================================

export type NotificationsReadPayload = NotificationsReadPayloadDto;

export type NotificationDismissedPayload = NotificationDismissedPayloadDto;

export type ChannelNotificationLevelUpdatedPayload =
  ChannelNotificationLevelUpdatedPayloadDto;

/** The saved settings, whole, as `GET /notifications/settings` returns them. */
export type NotificationSettingsUpdatedPayload = UserNotificationSettingsDto;

// =============================================================================
// Channel Lifecycle Payloads
// =============================================================================

export type ChannelCreatedPayload = ChannelCreatedPayloadDto;

export type ChannelUpdatedPayload = ChannelUpdatedPayloadDto;

export type ChannelPermissionsUpdatedPayload = ChannelPermissionsUpdatedPayloadDto;

export type ChannelDeletedPayload = ChannelDeletedPayloadDto;

// =============================================================================
// Private Channel Membership Payloads
// =============================================================================

export type PrivateChannelMembershipPayload = PrivateChannelMembershipPayloadDto;

// =============================================================================
// Community Asset Payloads
// =============================================================================

export type CommunityEmojiPayload = CommunityEmojiPayloadDto;

export type CommunitySoundPayload = CommunitySoundPayloadDto;

export type CommunityAliasGroupPayload = CommunityAliasGroupPayloadDto;

export type ChannelWebhookPayload = ChannelWebhookPayloadDto;

// =============================================================================
// Community Lifecycle Payloads
// =============================================================================

export type CommunityUpdatedPayload = CommunityUpdatedPayloadDto;

export type CommunityDeletedPayload = CommunityDeletedPayloadDto;

// =============================================================================
// Role Management Payloads
// =============================================================================

export type RoleCreatedPayload = RoleCreatedPayloadDto;

export type RoleUpdatedPayload = RoleUpdatedPayloadDto;

export type RoleDeletedPayload = RoleDeletedPayloadDto;

export type RoleAssignedPayload = RoleAssignedPayloadDto;

export type RoleUnassignedPayload = RoleUnassignedPayloadDto;

/** One instance role change affecting the receiving user. */
export type InstanceRolesUpdatedPayload = InstanceRolesUpdatedPayloadDto;

// =============================================================================
// User Profile Payloads
// =============================================================================

export type UserProfileUpdatedPayload = UserProfileUpdatedPayloadDto;

// =============================================================================
// Encrypted DM Payloads
// =============================================================================

/** E2EE_DEVICE_WAITING and E2EE_DEVICE_ADDED: one of your own devices. */
export type EeDevicePayload = EeDevicePayloadDto;

/** E2EE_LIST_CHANGED: your list, or that of someone you share a DM with, changed. */
export type EeListChangedPayload = EeListChangedPayloadDto;

/** DM_ENCRYPTION_CHANGED: fetch the DM's on/off records again. */
export type DmEncryptionChangedPayload = DmEncryptionChangedPayloadDto;

/** SEALED_REACTION_CHANGED: one person's encrypted reactions on one message. */
export type SealedReactionChangedPayload = SealedReactionChangedPayloadDto;

// =============================================================================
// Egress Payloads
// =============================================================================

export type EgressSegmentsReadyPayload = EgressSegmentsReadyPayloadDto;
export type ReplayClipReadyPayload = ReplayClipReadyPayloadDto;
export type ReplayClipFailedPayload = ReplayClipFailedPayloadDto;

// =============================================================================
// Server Events Payload Map
// =============================================================================

export type ServerEventPayloads = {
  // Session lifecycle
  [ServerEvents.TOKEN_EXPIRING]: TokenExpiringPayload;
  [ServerEvents.SESSION_TERMINATED]: SessionTerminatedPayload;
  [ServerEvents.DESKTOP_SIGN_IN]: DesktopSignInPayload;

  // Messaging: Channels
  [ServerEvents.NEW_MESSAGE]: NewMessagePayload;
  [ServerEvents.UPDATE_MESSAGE]: UpdateMessagePayload;
  [ServerEvents.DELETE_MESSAGE]: DeleteMessagePayload;

  // Message Reactions
  [ServerEvents.REACTION_ADDED]: ReactionAddedPayload;
  [ServerEvents.REACTION_REMOVED]: ReactionRemovedPayload;

  // Read Receipts
  [ServerEvents.READ_RECEIPT_UPDATED]: ReadReceiptUpdatedPayload;

  // Messaging: Direct Messages
  [ServerEvents.NEW_DM]: NewMessagePayload;

  // Direct Message Groups
  [ServerEvents.DM_GROUP_CREATED]: DmGroupCreatedPayload;
  [ServerEvents.DM_GROUP_MEMBER_ADDED]: DmGroupMemberAddedPayload;
  [ServerEvents.DM_GROUP_MEMBER_LEFT]: DmGroupMemberLeftPayload;

  // Mentions & Notifications
  [ServerEvents.NEW_NOTIFICATION]: NewNotificationPayload;
  [ServerEvents.NOTIFICATION_READ]: NotificationReadPayload;
  [ServerEvents.NOTIFICATIONS_READ]: NotificationsReadPayload;
  [ServerEvents.NOTIFICATION_DISMISSED]: NotificationDismissedPayload;
  [ServerEvents.CHANNEL_NOTIFICATION_LEVEL_UPDATED]: ChannelNotificationLevelUpdatedPayload;
  [ServerEvents.NOTIFICATION_SETTINGS_UPDATED]: NotificationSettingsUpdatedPayload;

  // Presence & Typing
  [ServerEvents.USER_ONLINE]: UserOnlinePayload;
  [ServerEvents.USER_OFFLINE]: UserOfflinePayload;
  [ServerEvents.USER_TYPING]: UserTypingPayload;

  // Voice Channels
  [ServerEvents.VOICE_CHANNEL_USER_JOINED]: VoiceChannelUserJoinedPayload;
  [ServerEvents.VOICE_CHANNEL_USER_LEFT]: VoiceChannelUserLeftPayload;
  [ServerEvents.VOICE_CHANNEL_USER_UPDATED]: VoiceChannelUserUpdatedPayload;

  // Soundboard
  [ServerEvents.SOUNDBOARD_SOUND_PLAYED]: SoundboardSoundPlayedPayload;
  [ServerEvents.SOUNDBOARD_SOUND_STOPPED]: SoundboardSoundStoppedPayload;
  [ServerEvents.ENTRANCE_SOUND_UPDATED]: EntranceSoundPayload;

  // DM Voice Calls
  [ServerEvents.DM_VOICE_CALL_STARTED]: DmVoiceCallStartedPayload;
  [ServerEvents.DM_VOICE_USER_JOINED]: DmVoiceUserJoinedPayload;
  [ServerEvents.DM_VOICE_USER_LEFT]: DmVoiceUserLeftPayload;
  [ServerEvents.DM_VOICE_USER_UPDATED]: DmVoiceUserUpdatedPayload;
  [ServerEvents.DM_VOICE_CALL_DECLINED]: DmVoiceCallDeclinedPayload;
  [ServerEvents.DM_VOICE_CALL_ENDED]: DmVoiceCallEndedPayload;

  // Replay Buffer (Screen Recording)
  [ServerEvents.REPLAY_BUFFER_STOPPED]: ReplayBufferStoppedPayload;
  [ServerEvents.REPLAY_BUFFER_FAILED]: ReplayBufferFailedPayload;

  // Channel Management
  [ServerEvents.CHANNELS_REORDERED]: ChannelsReorderedPayload;

  // Moderation Events
  [ServerEvents.USER_BANNED]: UserBannedPayload;
  [ServerEvents.USER_UNBANNED]: UserUnbannedPayload;
  [ServerEvents.USER_KICKED]: UserKickedPayload;
  [ServerEvents.USER_TIMED_OUT]: UserTimedOutPayload;
  [ServerEvents.TIMEOUT_REMOVED]: TimeoutRemovedPayload;
  [ServerEvents.MESSAGE_PINNED]: MessagePinnedPayload;
  [ServerEvents.MESSAGE_UNPINNED]: MessageUnpinnedPayload;
  [ServerEvents.NEW_THREAD_REPLY]: NewThreadReplyPayload;
  [ServerEvents.THREAD_REPLY_COUNT_UPDATED]: ThreadReplyCountUpdatedPayload;

  // Community Membership
  [ServerEvents.MEMBER_ADDED_TO_COMMUNITY]: MemberAddedToCommunityPayload;
  [ServerEvents.MEMBER_LEFT_COMMUNITY]: MemberLeftCommunityPayload;

  // Friends
  [ServerEvents.FRIEND_REQUEST_SENT]: FriendshipPayload;
  [ServerEvents.FRIEND_REQUEST_NOTIFY]: FriendRequestNotifyPayload;
  [ServerEvents.FRIEND_REQUEST_ACCEPTED]: FriendshipPayload;
  [ServerEvents.FRIEND_REQUEST_DECLINED]: FriendshipPayload;
  [ServerEvents.FRIEND_REQUEST_CANCELLED]: FriendshipPayload;
  [ServerEvents.FRIEND_REMOVED]: FriendshipPayload;
  [ServerEvents.USER_BLOCKS_CHANGED]: UserBlocksChangedPayload;

  // Channel Lifecycle
  [ServerEvents.CHANNEL_CREATED]: ChannelCreatedPayload;
  [ServerEvents.CHANNEL_UPDATED]: ChannelUpdatedPayload;
  [ServerEvents.CHANNEL_DELETED]: ChannelDeletedPayload;
  [ServerEvents.CHANNEL_PERMISSIONS_UPDATED]: ChannelPermissionsUpdatedPayload;

  // Private Channel Membership
  [ServerEvents.PRIVATE_CHANNEL_ADDED]: PrivateChannelMembershipPayload;
  [ServerEvents.PRIVATE_CHANNEL_REMOVED]: PrivateChannelMembershipPayload;

  // Community Assets
  [ServerEvents.CUSTOM_EMOJI_CREATED]: CommunityEmojiPayload;
  [ServerEvents.CUSTOM_EMOJI_DELETED]: CommunityEmojiPayload;
  [ServerEvents.SOUNDBOARD_SOUND_CREATED]: CommunitySoundPayload;
  [ServerEvents.SOUNDBOARD_SOUND_DELETED]: CommunitySoundPayload;
  [ServerEvents.ALIAS_GROUP_CREATED]: CommunityAliasGroupPayload;
  [ServerEvents.ALIAS_GROUP_UPDATED]: CommunityAliasGroupPayload;
  [ServerEvents.ALIAS_GROUP_DELETED]: CommunityAliasGroupPayload;
  [ServerEvents.ALIAS_GROUP_MEMBERS_UPDATED]: CommunityAliasGroupPayload;
  [ServerEvents.WEBHOOK_CREATED]: ChannelWebhookPayload;
  [ServerEvents.WEBHOOK_DELETED]: ChannelWebhookPayload;

  // Community Lifecycle
  [ServerEvents.COMMUNITY_UPDATED]: CommunityUpdatedPayload;
  [ServerEvents.COMMUNITY_DELETED]: CommunityDeletedPayload;

  // Role Management
  [ServerEvents.ROLE_CREATED]: RoleCreatedPayload;
  [ServerEvents.ROLE_UPDATED]: RoleUpdatedPayload;
  [ServerEvents.ROLE_DELETED]: RoleDeletedPayload;
  [ServerEvents.ROLE_ASSIGNED]: RoleAssignedPayload;
  [ServerEvents.ROLE_UNASSIGNED]: RoleUnassignedPayload;
  [ServerEvents.INSTANCE_ROLES_UPDATED]: InstanceRolesUpdatedPayload;

  // User Profile
  [ServerEvents.USER_PROFILE_UPDATED]: UserProfileUpdatedPayload;

  // Encrypted DMs
  [ServerEvents.E2EE_DEVICE_WAITING]: EeDevicePayload;
  [ServerEvents.E2EE_DEVICE_ADDED]: EeDevicePayload;
  [ServerEvents.E2EE_LIST_CHANGED]: EeListChangedPayload;
  [ServerEvents.DM_ENCRYPTION_CHANGED]: DmEncryptionChangedPayload;
  [ServerEvents.SEALED_REACTION_CHANGED]: SealedReactionChangedPayload;

  // Egress
  [ServerEvents.EGRESS_SEGMENTS_READY]: EgressSegmentsReadyPayload;
  [ServerEvents.REPLAY_CLIP_READY]: ReplayClipReadyPayload;
  [ServerEvents.REPLAY_CLIP_FAILED]: ReplayClipFailedPayload;

  // Acknowledgments & Errors
};

export type ServerEventHandler<E extends keyof ServerEventPayloads> = (
  payload: ServerEventPayloads[E]
) => void;

export type PayloadOf<E extends keyof ServerEventPayloads> = ServerEventPayloads[E];
