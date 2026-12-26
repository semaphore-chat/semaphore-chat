/**
 * Web Push payloads for DM calls (`DM_CALL_RING`, `DM_CALL_CANCEL`) and
 * notification reads (`NOTIFICATIONS_READ`).
 *
 * The backend encrypts this JSON to each push subscription (`aes128gcm`,
 * RFC 8291) and sends it through the server's own VAPID sender: to the
 * browser's push service for the web PWA, or to a UnifiedPush distributor
 * for the native Android app. Message notification pushes keep their own
 * shape (`{title, body, tag, data: {notificationId, type, ...}}`).
 *
 * Compatibility contract:
 * - The discriminator is `data.type`; these payloads also carry `data.v`
 *   (the schema version, 1). A reader ignores a `type` it does not know, and
 *   a `v` above the one it understands.
 * - These payloads never carry `data.notificationId`. Native builds before
 *   D10 PR 6 (`semaphore-core::notify::from_push_payload`) require it, so
 *   they drop call pushes safely instead of showing them as a message.
 * - An old web service worker shows any payload with a `title`: the ring as
 *   a plain notification that opens the DM, and the cancel as a "Missed
 *   call" / "Call ended" notification that replaces it (same `tag`).
 * - No avatars, message content, DM name or other members are sent.
 */

/** Current version of the DM call push payloads. */
export const DM_CALL_PUSH_VERSION = 1;

/** One notification tag per DM call, so a repeat replaces the last one. */
export function dmCallPushTag(dmGroupId: string): string {
  return `dm-call:${dmGroupId}`;
}

/** "X is calling": high urgency, TTL 30 s (the ring window). */
export interface DmCallRingPushPayload {
  title: string;
  body: string;
  /** `dmCallPushTag(dmGroupId)` */
  tag: string;
  data: {
    type: 'DM_CALL_RING';
    v: number;
    directMessageGroupId: string;
    callerId: string;
    /** Display name, else username; bidi controls stripped */
    callerName: string;
    isGroup: boolean;
    /** Epoch ms */
    startedAt: number;
    /** Epoch ms: stop ringing after this */
    expiresAt: number;
    /**
     * Authorizes POST /api/voice-presence/push/decline for this user and
     * this call only, for 60 s. Absent when the server has no JWT_SECRET.
     */
    declineToken?: string;
  };
}

/**
 * Why a ring stops: the call ended without this user joining (`ended`),
 * this user declined it (`declined`) or joined it (`answered`) somewhere.
 */
export type DmCallCancelReason = 'ended' | 'declined' | 'answered';

/**
 * Stop ringing. Sent once per rung user. `ended` is shown as "Missed call
 * from X"; `declined` and `answered` only close the ringing notification.
 */
export interface DmCallCancelPushPayload {
  title: string;
  body: string;
  tag: string;
  data: {
    type: 'DM_CALL_CANCEL';
    v: number;
    directMessageGroupId: string;
    reason: DmCallCancelReason;
    callerName: string;
    /**
     * Epoch ms: the ring's `startedAt` for the call this is about. A device
     * ringing a later call ignores the cancel. Absent when the server no longer knows the start.
     */
    startedAt?: number;
  };
}

/**
 * This user answered or declined the call on a device. Sent in place of the
 * cancel to Apple's push service only, where every push has to show
 * something.
 */
export interface DmCallHandledPushPayload {
  title: string;
  body: string;
  /** `dmCallPushTag(dmGroupId)` */
  tag: string;
  data: {
    type: 'DM_CALL_HANDLED';
    v: number;
    directMessageGroupId: string;
    reason: 'answered' | 'declined';
    callerName: string;
    /** As on the cancel */
    startedAt?: number;
  };
}

export type DmCallPushPayload = DmCallRingPushPayload | DmCallCancelPushPayload;

/** Current version of the notification read push payload. */
export const NOTIFICATION_READ_PUSH_VERSION = 1;

export type NotificationReadPushScope = 'channel' | 'directMessage' | 'all';

/**
 * Tells a phone to withdraw a conversation's pushed notifications. Sent only
 * to Android subscriptions: browsers would show an empty notification.
 */
export interface NotificationReadPushPayload {
  title: '';
  body: '';
  data: {
    type: 'NOTIFICATIONS_READ';
    v: number;
    scope: NotificationReadPushScope;
    /**
     * Epoch ms: createdAt of the newest notification the read covers. The
     * phone removes pushed messages whose `sentAt` is at or before it, or
     * whose `sentAt` is unknown.
     */
    readUpTo: number;
    channelId?: string;
    directMessageGroupId?: string;
  };
}

/** Current version of the friend request push payloads. */
export const FRIEND_REQUEST_PUSH_VERSION = 1;

/** One notification tag per friend request, so a repeat replaces itself. */
export function friendRequestPushTag(friendshipId: string): string {
  return `friend-request:${friendshipId}`;
}

/**
 * "X sent you a friend request". Like call pushes, it never carries
 * `data.notificationId`, so released native apps drop it.
 */
export interface FriendRequestPushPayload {
  /** `senderName` */
  title: string;
  body: string;
  /** `friendRequestPushTag(friendshipId)` */
  tag: string;
  data: {
    type: 'FRIEND_REQUEST';
    v: number;
    friendshipId: string;
    senderId: string;
    /** Display name, else username; bidi controls stripped */
    senderName: string;
    senderAvatarFileId?: string;
    /** Epoch ms */
    sentAt: number;
  };
}

/**
 * The request was answered or withdrawn: remove its alert. Sent only to
 * Android subscriptions: browsers would show an empty notification.
 */
export interface FriendRequestWithdrawnPushPayload {
  title: '';
  body: '';
  /** `friendRequestPushTag(friendshipId)` */
  tag: string;
  data: {
    type: 'FRIEND_REQUEST_WITHDRAWN';
    v: number;
    friendshipId: string;
  };
}
