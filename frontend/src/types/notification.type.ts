/**
 * Notification Types
 *
 * Type definitions for the notifications system matching backend Prisma models.
 */

import { NotificationType } from '@semaphore-chat/shared';
import type { NotificationDto } from '../api-client/types.gen';

export { NotificationType, type NewNotificationPayload, type NotificationReadPayload } from '@semaphore-chat/shared';

export interface Notification {
  id: string;
  userId: string;
  // Accepts both the shared enum and the generated API client's literal union
  // so NotificationDto values are assignable to Notification.
  type: NotificationType | NotificationDto['type'];
  messageId: string | null;
  channelId: string | null;
  directMessageGroupId: string | null;
  communityId?: string | null;
  authorId: string;
  /** Set when the message is a thread reply: its parent, whose thread a click opens. */
  parentMessageId?: string | null;
  read: boolean;
  dismissed: boolean;
  createdAt: string;

  // Populated relations
  author?: {
    id: string;
    username: string;
    displayName?: string | null;
    avatarUrl?: string | null;
  };
  message?: {
    id: string;
    spans: Array<{
      type: string;
      text?: string | null;
      userId?: string | null;
      specialKind?: string | null;
    }>;
  } | null;
}

export interface UpdateNotificationSettingsDto {
  desktopEnabled?: boolean;
  playSound?: boolean;
  soundType?: 'default' | 'mention' | 'dm';
  doNotDisturb?: boolean;
  dndStartTime?: string; // HH:mm format
  dndEndTime?: string; // HH:mm format
  defaultChannelLevel?: 'all' | 'mentions' | 'none';
  dmNotifications?: boolean;
  friendRequestNotifications?: boolean;
}
