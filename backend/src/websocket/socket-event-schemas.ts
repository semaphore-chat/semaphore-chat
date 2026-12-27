import { Type } from '@nestjs/common';
import { ClientEvents, ServerEvents } from '@semaphore-chat/shared';
import { AddReactionDto } from '@/messages/dto/add-reaction.dto';
import { EntranceSoundDto } from '@/soundboard/dto/entrance-sound.dto';
import { CreateMessageDto } from '@/messages/dto/create-message.dto';
import {
  DeleteMessagePayloadDto,
  MessagePinnedPayloadDto,
  MessageUnpinnedPayloadDto,
  NewMessagePayloadDto,
  NewThreadReplyPayloadDto,
  ReactionAddedPayloadDto,
  ReactionRemovedPayloadDto,
  ThreadReplyCountUpdatedPayloadDto,
  UpdateMessagePayloadDto,
} from '@/messages/dto/message-events.dto';
import { UserNotificationSettingsDto } from '@/notifications/dto/notification-response.dto';
import { RemoveReactionDto } from '@/messages/dto/remove-reaction.dto';
import { SendAckDto } from '@/messages/dto/send-ack.dto';
import { MarkAsReadDto } from '@/read-receipts/dto/mark-as-read.dto';
import { ReauthenticateDto } from '@/rooms/dto/reauthenticate.dto';
import { SendThreadReplyDto } from '@/threads/dto/send-thread-reply.dto';
import { TypingEventDto } from '@/messages/dto/typing-event.dto';
import {
  ChannelCreatedPayloadDto,
  ChannelDeletedPayloadDto,
  ChannelPermissionsUpdatedPayloadDto,
  ChannelsReorderedPayloadDto,
  ChannelUpdatedPayloadDto,
  ChannelWebhookPayloadDto,
  CommunityAliasGroupPayloadDto,
  CommunityDeletedPayloadDto,
  CommunityEmojiPayloadDto,
  CommunitySoundPayloadDto,
  CommunityUpdatedPayloadDto,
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
  NewNotificationPayloadDto,
  NotificationDismissedPayloadDto,
  ChannelNotificationLevelUpdatedPayloadDto,
  NotificationReadPayloadDto,
  NotificationsReadPayloadDto,
  PresenceOnlineDto,
  PrivateChannelMembershipPayloadDto,
  ReadReceiptUpdatedPayloadDto,
  ReauthenticateResultDto,
  ReplayBufferFailedPayloadDto,
  ReplayBufferStoppedPayloadDto,
  RoleAssignedPayloadDto,
  RoleCreatedPayloadDto,
  RoleDeletedPayloadDto,
  RoleUnassignedPayloadDto,
  RoleUpdatedPayloadDto,
  SessionTerminatedPayloadDto,
  SubscribeAllResultDto,
  DesktopSignInPayloadDto,
  EeDevicePayloadDto,
  EeListChangedPayloadDto,
  DmEncryptionChangedPayloadDto,
  SealedReactionChangedPayloadDto,
  TimeoutRemovedPayloadDto,
  TokenExpiringPayloadDto,
  UserBannedPayloadDto,
  UserKickedPayloadDto,
  UserPresencePayloadDto,
  UserProfileUpdatedPayloadDto,
  UserTimedOutPayloadDto,
  UserTypingPayloadDto,
  UserUnbannedPayloadDto,
  SoundboardSoundPlayedPayloadDto,
  SoundboardSoundStoppedPayloadDto,
  VoiceChannelUserJoinedPayloadDto,
  VoiceChannelUserLeftPayloadDto,
  VoiceChannelUserUpdatedPayloadDto,
} from './dto/socket-events.dto';

// SUBSCRIBE_ALL takes no payload, only an ack.
type PayloadClientEvent = Exclude<ClientEvents, ClientEvents.SUBSCRIBE_ALL>;

/**
 * Which schema each socket event's payload follows. The classes join the OpenAPI
 * components (createOpenApiDocument), and buildSocketEventIndex() publishes this
 * map as socket-events.json, so a generated client gets one type per shape and
 * only has to read event names from here.
 */
export const SERVER_EVENT_SCHEMAS = {
  [ServerEvents.NEW_MESSAGE]: NewMessagePayloadDto,
  [ServerEvents.NEW_DM]: NewMessagePayloadDto,
  [ServerEvents.DM_GROUP_CREATED]: DmGroupCreatedPayloadDto,
  [ServerEvents.DM_GROUP_MEMBER_ADDED]: DmGroupMemberAddedPayloadDto,
  [ServerEvents.DM_GROUP_MEMBER_LEFT]: DmGroupMemberLeftPayloadDto,
  [ServerEvents.UPDATE_MESSAGE]: UpdateMessagePayloadDto,
  [ServerEvents.DELETE_MESSAGE]: DeleteMessagePayloadDto,
  [ServerEvents.REACTION_ADDED]: ReactionAddedPayloadDto,
  [ServerEvents.REACTION_REMOVED]: ReactionRemovedPayloadDto,
  [ServerEvents.NEW_THREAD_REPLY]: NewThreadReplyPayloadDto,
  [ServerEvents.THREAD_REPLY_COUNT_UPDATED]: ThreadReplyCountUpdatedPayloadDto,
  [ServerEvents.MESSAGE_PINNED]: MessagePinnedPayloadDto,
  [ServerEvents.MESSAGE_UNPINNED]: MessageUnpinnedPayloadDto,
  [ServerEvents.TOKEN_EXPIRING]: TokenExpiringPayloadDto,
  [ServerEvents.SESSION_TERMINATED]: SessionTerminatedPayloadDto,
  [ServerEvents.DESKTOP_SIGN_IN]: DesktopSignInPayloadDto,
  [ServerEvents.READ_RECEIPT_UPDATED]: ReadReceiptUpdatedPayloadDto,
  [ServerEvents.NEW_NOTIFICATION]: NewNotificationPayloadDto,
  [ServerEvents.NOTIFICATION_READ]: NotificationReadPayloadDto,
  [ServerEvents.NOTIFICATIONS_READ]: NotificationsReadPayloadDto,
  [ServerEvents.NOTIFICATION_DISMISSED]: NotificationDismissedPayloadDto,
  [ServerEvents.CHANNEL_NOTIFICATION_LEVEL_UPDATED]:
    ChannelNotificationLevelUpdatedPayloadDto,
  [ServerEvents.NOTIFICATION_SETTINGS_UPDATED]: UserNotificationSettingsDto,
  [ServerEvents.USER_ONLINE]: UserPresencePayloadDto,
  [ServerEvents.USER_OFFLINE]: UserPresencePayloadDto,
  [ServerEvents.USER_TYPING]: UserTypingPayloadDto,
  [ServerEvents.VOICE_CHANNEL_USER_JOINED]: VoiceChannelUserJoinedPayloadDto,
  [ServerEvents.VOICE_CHANNEL_USER_LEFT]: VoiceChannelUserLeftPayloadDto,
  [ServerEvents.VOICE_CHANNEL_USER_UPDATED]: VoiceChannelUserUpdatedPayloadDto,
  [ServerEvents.SOUNDBOARD_SOUND_PLAYED]: SoundboardSoundPlayedPayloadDto,
  [ServerEvents.SOUNDBOARD_SOUND_STOPPED]: SoundboardSoundStoppedPayloadDto,
  [ServerEvents.ENTRANCE_SOUND_UPDATED]: EntranceSoundDto,
  [ServerEvents.DM_VOICE_CALL_STARTED]: DmVoiceCallStartedPayloadDto,
  [ServerEvents.DM_VOICE_USER_JOINED]: DmVoiceUserJoinedPayloadDto,
  [ServerEvents.DM_VOICE_USER_LEFT]: DmVoiceUserLeftPayloadDto,
  [ServerEvents.DM_VOICE_USER_UPDATED]: DmVoiceUserUpdatedPayloadDto,
  [ServerEvents.DM_VOICE_CALL_DECLINED]: DmVoiceCallDeclinedPayloadDto,
  [ServerEvents.DM_VOICE_CALL_ENDED]: DmVoiceCallEndedPayloadDto,
  [ServerEvents.REPLAY_BUFFER_STOPPED]: ReplayBufferStoppedPayloadDto,
  [ServerEvents.REPLAY_BUFFER_FAILED]: ReplayBufferFailedPayloadDto,
  [ServerEvents.EGRESS_SEGMENTS_READY]: EgressSegmentsReadyPayloadDto,
  [ServerEvents.REPLAY_CLIP_READY]: ReplayClipReadyPayloadDto,
  [ServerEvents.REPLAY_CLIP_FAILED]: ReplayClipFailedPayloadDto,
  [ServerEvents.CHANNELS_REORDERED]: ChannelsReorderedPayloadDto,
  [ServerEvents.CHANNEL_CREATED]: ChannelCreatedPayloadDto,
  [ServerEvents.CHANNEL_UPDATED]: ChannelUpdatedPayloadDto,
  [ServerEvents.CHANNEL_DELETED]: ChannelDeletedPayloadDto,
  [ServerEvents.CHANNEL_PERMISSIONS_UPDATED]:
    ChannelPermissionsUpdatedPayloadDto,
  [ServerEvents.PRIVATE_CHANNEL_ADDED]: PrivateChannelMembershipPayloadDto,
  [ServerEvents.PRIVATE_CHANNEL_REMOVED]: PrivateChannelMembershipPayloadDto,
  [ServerEvents.CUSTOM_EMOJI_CREATED]: CommunityEmojiPayloadDto,
  [ServerEvents.CUSTOM_EMOJI_DELETED]: CommunityEmojiPayloadDto,
  [ServerEvents.SOUNDBOARD_SOUND_CREATED]: CommunitySoundPayloadDto,
  [ServerEvents.SOUNDBOARD_SOUND_DELETED]: CommunitySoundPayloadDto,
  [ServerEvents.ALIAS_GROUP_CREATED]: CommunityAliasGroupPayloadDto,
  [ServerEvents.ALIAS_GROUP_UPDATED]: CommunityAliasGroupPayloadDto,
  [ServerEvents.ALIAS_GROUP_DELETED]: CommunityAliasGroupPayloadDto,
  [ServerEvents.ALIAS_GROUP_MEMBERS_UPDATED]: CommunityAliasGroupPayloadDto,
  [ServerEvents.WEBHOOK_CREATED]: ChannelWebhookPayloadDto,
  [ServerEvents.WEBHOOK_DELETED]: ChannelWebhookPayloadDto,
  [ServerEvents.USER_BANNED]: UserBannedPayloadDto,
  [ServerEvents.USER_UNBANNED]: UserUnbannedPayloadDto,
  [ServerEvents.USER_KICKED]: UserKickedPayloadDto,
  [ServerEvents.USER_TIMED_OUT]: UserTimedOutPayloadDto,
  [ServerEvents.TIMEOUT_REMOVED]: TimeoutRemovedPayloadDto,
  [ServerEvents.MEMBER_ADDED_TO_COMMUNITY]: MemberAddedToCommunityPayloadDto,
  [ServerEvents.MEMBER_LEFT_COMMUNITY]: MemberLeftCommunityPayloadDto,
  [ServerEvents.FRIEND_REQUEST_SENT]: FriendshipPayloadDto,
  [ServerEvents.FRIEND_REQUEST_NOTIFY]: FriendRequestNotifyPayloadDto,
  [ServerEvents.FRIEND_REQUEST_ACCEPTED]: FriendshipPayloadDto,
  [ServerEvents.FRIEND_REQUEST_DECLINED]: FriendshipPayloadDto,
  [ServerEvents.FRIEND_REQUEST_CANCELLED]: FriendshipPayloadDto,
  [ServerEvents.FRIEND_REMOVED]: FriendshipPayloadDto,
  [ServerEvents.USER_BLOCKS_CHANGED]: UserBlocksChangedPayloadDto,
  [ServerEvents.COMMUNITY_UPDATED]: CommunityUpdatedPayloadDto,
  [ServerEvents.COMMUNITY_DELETED]: CommunityDeletedPayloadDto,
  [ServerEvents.ROLE_CREATED]: RoleCreatedPayloadDto,
  [ServerEvents.ROLE_UPDATED]: RoleUpdatedPayloadDto,
  [ServerEvents.ROLE_DELETED]: RoleDeletedPayloadDto,
  [ServerEvents.ROLE_ASSIGNED]: RoleAssignedPayloadDto,
  [ServerEvents.ROLE_UNASSIGNED]: RoleUnassignedPayloadDto,
  [ServerEvents.INSTANCE_ROLES_UPDATED]: InstanceRolesUpdatedPayloadDto,
  [ServerEvents.USER_PROFILE_UPDATED]: UserProfileUpdatedPayloadDto,
  [ServerEvents.E2EE_DEVICE_WAITING]: EeDevicePayloadDto,
  [ServerEvents.E2EE_DEVICE_ADDED]: EeDevicePayloadDto,
  [ServerEvents.E2EE_LIST_CHANGED]: EeListChangedPayloadDto,
  [ServerEvents.DM_ENCRYPTION_CHANGED]: DmEncryptionChangedPayloadDto,
  [ServerEvents.SEALED_REACTION_CHANGED]: SealedReactionChangedPayloadDto,
} satisfies Record<ServerEvents, Type<unknown>>;

export const CLIENT_EVENT_SCHEMAS = {
  [ClientEvents.SEND_MESSAGE]: CreateMessageDto,
  [ClientEvents.SEND_DM]: CreateMessageDto,
  [ClientEvents.ADD_REACTION]: AddReactionDto,
  [ClientEvents.REMOVE_REACTION]: RemoveReactionDto,
  [ClientEvents.SEND_THREAD_REPLY]: SendThreadReplyDto,
  [ClientEvents.PRESENCE_ONLINE]: PresenceOnlineDto,
  [ClientEvents.REAUTHENTICATE]: ReauthenticateDto,
  [ClientEvents.MARK_AS_READ]: MarkAsReadDto,
  [ClientEvents.TYPING_START]: TypingEventDto,
  [ClientEvents.TYPING_STOP]: TypingEventDto,
} satisfies Record<PayloadClientEvent, Type<unknown>>;

/** The acknowledgement a client event answers with, where it has a schema. */
export const CLIENT_EVENT_ACK_SCHEMAS = {
  // Servers up to 0.15.x never answer it.
  [ClientEvents.SUBSCRIBE_ALL]: SubscribeAllResultDto,
  [ClientEvents.REAUTHENTICATE]: ReauthenticateResultDto,
  // For a client that connected with `auth.protocol: 2`; others get the plain id.
  [ClientEvents.SEND_MESSAGE]: SendAckDto,
  [ClientEvents.SEND_DM]: SendAckDto,
  [ClientEvents.SEND_THREAD_REPLY]: SendAckDto,
} satisfies Partial<Record<ClientEvents, Type<unknown>>>;

export const SOCKET_EVENT_SCHEMAS: Type<unknown>[] = [
  ...new Set([
    ...Object.values(SERVER_EVENT_SCHEMAS),
    ...Object.values(CLIENT_EVENT_SCHEMAS),
    ...Object.values(CLIENT_EVENT_ACK_SCHEMAS),
  ]),
];

const componentRef = (schema: Type<unknown>) => ({
  $ref: `./openapi.json#/components/schemas/${schema.name}`,
});

const byEventName = <T>(entries: Record<string, T>) =>
  Object.fromEntries(
    Object.entries(entries).sort(([a], [b]) => a.localeCompare(b)),
  );

export function buildSocketEventIndex() {
  const client: Record<string, object> = {
    [ClientEvents.SUBSCRIBE_ALL]: {},
  };
  for (const [event, schema] of Object.entries(CLIENT_EVENT_SCHEMAS)) {
    client[event] = { payload: componentRef(schema) };
  }
  for (const [event, schema] of Object.entries(CLIENT_EVENT_ACK_SCHEMAS)) {
    client[event] = { ...client[event], ack: componentRef(schema) };
  }

  return {
    description:
      'Socket.IO events and the OpenAPI component each payload follows. Readers must ignore unknown events and unknown fields, and treat an unknown enum value as a fallback.',
    server: byEventName(
      Object.fromEntries(
        Object.entries(SERVER_EVENT_SCHEMAS).map(([event, schema]) => [
          event,
          { payload: componentRef(schema) },
        ]),
      ),
    ),
    client: byEventName(client),
  };
}
