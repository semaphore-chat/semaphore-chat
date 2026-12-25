/**
 * Notification Utility
 *
 * The browser Notification API, with permission management.
 */

import { isSecureContext } from './platform';
import { logger } from './logger';
import { NotificationType } from '../types/notification.type';

/**
 * Browser notification permission states
 */
export type NotificationPermission = 'default' | 'granted' | 'denied';

/**
 * Check if notification permission is currently granted
 */
export const isNotificationPermissionGranted = (): boolean => {
  return getNotificationPermission() === 'granted';
};

/**
 * Check if notifications are supported in the current environment
 */
export const supportsNotifications = (): boolean => {
  // Check for Notification API support and secure context
  return (
    typeof window !== 'undefined' &&
    'Notification' in window &&
    isSecureContext()
  );
};

/**
 * Get current notification permission status
 */
export const getNotificationPermission = (): NotificationPermission => {
  if (!supportsNotifications()) {
    return 'denied';
  }

  return Notification.permission as NotificationPermission;
};

/**
 * Request notification permission from the user
 * Returns the permission status after the request
 */
export const requestNotificationPermission = async (): Promise<NotificationPermission> => {
  if (!supportsNotifications()) {
    logger.warn('[Notifications] Notifications not supported in this environment');
    return 'denied';
  }

  try {
    const permission = await Notification.requestPermission();
    return permission as NotificationPermission;
  } catch (error) {
    logger.error('[Notifications] Error requesting permission:', error);
    return 'denied';
  }
};

/**
 * Options for showing a notification
 */
export interface ShowNotificationOptions {
  title: string;
  body?: string;
  icon?: string;
  tag?: string; // Unique identifier to replace existing notifications
  data?: Record<string, unknown>; // Custom data to attach to the notification
  requireInteraction?: boolean; // Keep notification visible until user interacts
  silent?: boolean; // Don't play sound
  onClick?: () => void; // Callback when notification is clicked
}

/**
 * Show a notification
 */
export const showNotification = async (
  options: ShowNotificationOptions
): Promise<globalThis.Notification | null> => {
  const permission = getNotificationPermission();

  if (permission !== 'granted') {
    logger.warn('[Notifications] Permission not granted, cannot show notification');
    return null;
  }

  return showBrowserNotification(options);
};

/**
 * Show a browser notification using the Notification API
 */
const showBrowserNotification = (
  options: ShowNotificationOptions
): globalThis.Notification | null => {
  try {
    const notification = new Notification(options.title, {
      body: options.body,
      icon: options.icon,
      tag: options.tag,
      data: options.data,
      requireInteraction: options.requireInteraction,
      silent: options.silent,
    });

    if (options.onClick) {
      notification.onclick = () => {
        options.onClick?.();
        notification.close();
      };
    }

    return notification;
  } catch (error) {
    logger.error('[Notifications] Error showing browser notification:', error);
    return null;
  }
};

/**
 * Format notification content based on notification type
 */
export interface FormatNotificationParams {
  type: NotificationType;
  authorUsername: string;
  messageText?: string;
  channelName?: string;
  dmGroupName?: string;
}

export const formatNotificationContent = (
  params: FormatNotificationParams
): { title: string; body: string } => {
  const { type, authorUsername, messageText, channelName, dmGroupName } = params;

  switch (type) {
    case NotificationType.USER_MENTION:
      return {
        title: `${authorUsername} mentioned you${channelName ? ` in #${channelName}` : ''}`,
        body: messageText || 'New mention',
      };

    case NotificationType.SPECIAL_MENTION:
      return {
        title: `${authorUsername} mentioned everyone${channelName ? ` in #${channelName}` : ''}`,
        body: messageText || 'New mention',
      };

    case NotificationType.DIRECT_MESSAGE:
      return {
        title: dmGroupName || `${authorUsername}`,
        body: messageText || 'New message',
      };

    case NotificationType.CHANNEL_MESSAGE:
      return {
        title: `${authorUsername}${channelName ? ` in #${channelName}` : ''}`,
        body: messageText || 'New message',
      };

    default:
      return {
        title: 'New notification',
        body: messageText || '',
      };
  }
};

export default {
  supportsNotifications,
  getNotificationPermission,
  requestNotificationPermission,
  showNotification,
  formatNotificationContent,
};
