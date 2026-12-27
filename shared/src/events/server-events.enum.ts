/**
 * Events emitted by the server and handled by the client.
 */
export enum ServerEvents {
  // Session lifecycle
  /** The socket's access token expires soon: refresh it and REAUTHENTICATE. */
  TOKEN_EXPIRING = 'tokenExpiring',
  /** Sent right before the server disconnects the socket, with the reason. */
  SESSION_TERMINATED = 'sessionTerminated',
  /** A desktop app was signed in to this account through a browser approval. */
  DESKTOP_SIGN_IN = 'desktopSignIn',

  // Messaging: Channels
  NEW_MESSAGE = 'newMessage',
  UPDATE_MESSAGE = 'updateMessage',
  DELETE_MESSAGE = 'deleteMessage',

  // Message Reactions
  REACTION_ADDED = 'reactionAdded',
  REACTION_REMOVED = 'reactionRemoved',

  // Read Receipts
  READ_RECEIPT_UPDATED = 'readReceiptUpdated',

  // Messaging: Direct Messages
  NEW_DM = 'newDirectMessage',

  // Direct Message Groups
  /** A group this user belongs to was created: refetch the DM list. */
  DM_GROUP_CREATED = 'dmGroupCreated',
  DM_GROUP_MEMBER_ADDED = 'dmGroupMemberAdded',
  DM_GROUP_MEMBER_LEFT = 'dmGroupMemberLeft',

  // Mentions & Notifications
  NEW_NOTIFICATION = 'newNotification',
  NOTIFICATION_READ = 'notificationRead',
  /** Notifications were marked read in bulk: refetch the list and the badge. */
  NOTIFICATIONS_READ = 'notificationsRead',
  NOTIFICATION_DISMISSED = 'notificationDismissed',
  /** The user set or cleared a channel's notification level (own sessions only). */
  CHANNEL_NOTIFICATION_LEVEL_UPDATED = 'channelNotificationLevelUpdated',
  /** The user saved their notification settings (own sessions only). */
  NOTIFICATION_SETTINGS_UPDATED = 'notificationSettingsUpdated',

  // Presence & Typing
  USER_ONLINE = 'userOnline',
  USER_OFFLINE = 'userOffline',
  USER_TYPING = 'userTyping',

  // Voice Channels
  VOICE_CHANNEL_USER_JOINED = 'voiceChannelUserJoined',
  VOICE_CHANNEL_USER_LEFT = 'voiceChannelUserLeft',
  VOICE_CHANNEL_USER_UPDATED = 'voiceChannelUserUpdated',

  // Soundboard
  /** Someone in a voice channel pressed a sound; see its `carrier`. */
  SOUNDBOARD_SOUND_PLAYED = 'soundboardSoundPlayed',
  /** Stop it, if `userId` is who played that `playId`. */
  SOUNDBOARD_SOUND_STOPPED = 'soundboardSoundStopped',
  /** The user's own entrance sound choice changed: refresh it (own sessions only). */
  ENTRANCE_SOUND_UPDATED = 'entranceSoundUpdated',

  // DM Voice Calls
  DM_VOICE_CALL_STARTED = 'dmVoiceCallStarted',
  DM_VOICE_USER_JOINED = 'dmVoiceUserJoined',
  DM_VOICE_USER_LEFT = 'dmVoiceUserLeft',
  DM_VOICE_USER_UPDATED = 'dmVoiceUserUpdated',
  DM_VOICE_CALL_DECLINED = 'dmVoiceCallDeclined',
  DM_VOICE_CALL_ENDED = 'dmVoiceCallEnded',

  // Replay Buffer (Screen Recording)
  REPLAY_BUFFER_STOPPED = 'replayBufferStopped',
  REPLAY_BUFFER_FAILED = 'replayBufferFailed',

  // Channel Management
  CHANNELS_REORDERED = 'channelsReordered',

  // Moderation Events
  USER_BANNED = 'userBanned',
  /** A ban was lifted: refetch the ban list and the moderation log. */
  USER_UNBANNED = 'userUnbanned',
  USER_KICKED = 'userKicked',
  USER_TIMED_OUT = 'userTimedOut',
  TIMEOUT_REMOVED = 'timeoutRemoved',
  MESSAGE_PINNED = 'messagePinned',
  MESSAGE_UNPINNED = 'messageUnpinned',

  // Thread Events
  NEW_THREAD_REPLY = 'newThreadReply',
  THREAD_REPLY_COUNT_UPDATED = 'threadReplyCountUpdated',

  // Community Membership
  MEMBER_ADDED_TO_COMMUNITY = 'memberAddedToCommunity',
  /** The user left a community by their own choice (sent to the leaver's own sessions only). */
  MEMBER_LEFT_COMMUNITY = 'memberLeftCommunity',

  // Friends
  /** Someone sent this user a friend request. */
  FRIEND_REQUEST_SENT = 'friendRequestSent',
  /** Alert this user to an incoming friend request (receiver only, after the settings and spam checks). */
  FRIEND_REQUEST_NOTIFY = 'friendRequestNotify',
  /** A friend request involving this user was accepted. */
  FRIEND_REQUEST_ACCEPTED = 'friendRequestAccepted',
  /** The recipient declined the request this user sent. */
  FRIEND_REQUEST_DECLINED = 'friendRequestDeclined',
  /** The sender withdrew the request this user received. */
  FRIEND_REQUEST_CANCELLED = 'friendRequestCancelled',
  /** The other person ended the friendship. */
  FRIEND_REMOVED = 'friendRemoved',
  /** This user blocked or unblocked someone (sent to the blocker's own sessions only): refetch the block list. */
  USER_BLOCKS_CHANGED = 'userBlocksChanged',

  // Channel Lifecycle
  CHANNEL_CREATED = 'channelCreated',
  CHANNEL_UPDATED = 'channelUpdated',
  CHANNEL_DELETED = 'channelDeleted',
  /** A channel's permission overwrites changed: refetch channel permissions. */
  CHANNEL_PERMISSIONS_UPDATED = 'channelPermissionsUpdated',

  // Community Lifecycle
  COMMUNITY_UPDATED = 'communityUpdated',
  COMMUNITY_DELETED = 'communityDeleted',

  // Role Management
  ROLE_CREATED = 'roleCreated',
  ROLE_UPDATED = 'roleUpdated',
  ROLE_DELETED = 'roleDeleted',
  ROLE_ASSIGNED = 'roleAssigned',
  ROLE_UNASSIGNED = 'roleUnassigned',
  /** The user's own instance roles changed: refetch them and re-gate Admin. */
  INSTANCE_ROLES_UPDATED = 'instanceRolesUpdated',

  // Private Channel Membership
  /** The user was added to a private channel: refetch their channel list. */
  PRIVATE_CHANNEL_ADDED = 'privateChannelAdded',
  /** The user was removed from a private channel. */
  PRIVATE_CHANNEL_REMOVED = 'privateChannelRemoved',

  // Community Assets
  CUSTOM_EMOJI_CREATED = 'customEmojiCreated',
  CUSTOM_EMOJI_DELETED = 'customEmojiDeleted',
  SOUNDBOARD_SOUND_CREATED = 'soundboardSoundCreated',
  SOUNDBOARD_SOUND_DELETED = 'soundboardSoundDeleted',
  ALIAS_GROUP_CREATED = 'aliasGroupCreated',
  ALIAS_GROUP_UPDATED = 'aliasGroupUpdated',
  ALIAS_GROUP_DELETED = 'aliasGroupDeleted',
  /** An alias group's members were added, removed or replaced. */
  ALIAS_GROUP_MEMBERS_UPDATED = 'aliasGroupMembersUpdated',
  WEBHOOK_CREATED = 'webhookCreated',
  WEBHOOK_DELETED = 'webhookDeleted',

  // User Profile
  USER_PROFILE_UPDATED = 'userProfileUpdated',

  // Encrypted DMs: device lists and own devices
  /** A device of yours waits for a listed device to approve it (ids only). */
  E2EE_DEVICE_WAITING = 'e2eeDeviceWaiting',
  /** One of your devices was added to your list (ids only). */
  E2EE_DEVICE_ADDED = 'e2eeDeviceAdded',
  /** Your device list, or that of someone you share a DM with, changed (ids only). */
  E2EE_LIST_CHANGED = 'e2eeListChanged',
  /** A DM you are in has new on/off records (ids only). */
  DM_ENCRYPTION_CHANGED = 'dmEncryptionChanged',
  /** A person's encrypted reactions on a message changed. */
  SEALED_REACTION_CHANGED = 'sealedReactionChanged',

  // Egress
  EGRESS_SEGMENTS_READY = 'egressSegmentsReady',
  // A passthrough replay clip finished encoding (or failed); see replay/capture-async
  REPLAY_CLIP_READY = 'replayClipReady',
  REPLAY_CLIP_FAILED = 'replayClipFailed',
}
