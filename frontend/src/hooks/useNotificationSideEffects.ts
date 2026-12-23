/**
 * useNotificationSideEffects Hook
 *
 * Handles UI side effects for notifications: desktop notifications, sounds,
 * Electron click handling, and navigation. Uses useServerEvent() to subscribe
 * to notification events from the SocketHub.
 *
 * Cache updates are handled by notificationHandlers.ts in the hub — this hook
 * is for side effects only.
 */

import { useEffect, useCallback, useRef } from 'react';
import { useNavigate, useLocation } from 'react-router-dom';
import { useQuery, useQueryClient } from '@tanstack/react-query';
import { ServerEvents, NotificationType } from '@semaphore-chat/shared';
import type {
  NewNotificationPayload,
  NotificationDismissedPayload,
  NotificationReadPayload,
  NotificationsReadPayload,
} from '@semaphore-chat/shared';
import { notificationsControllerGetSettingsOptions } from '../api-client/@tanstack/react-query.gen';
import { useServerEvent } from '../socket-hub/useServerEvent';
import { isDndActive } from '../utils/dnd';
import { plainSpanText } from '../utils/notificationHelpers';
import { formatNotificationContent, getNotificationPermission } from '../utils/notifications';
import {
  closeMessageAlerts,
  dropMessageAlert,
  expectMessageAlert,
  isMessageAlertPending,
  raiseMessageAlert,
} from '../utils/messageAlerts';
import { isNotificationShown, markNotificationAsShown } from '../utils/notificationTracking';
import { getActiveDmGroupId } from '../utils/activeDmTracking';
import { useElectronAPI } from '../contexts/ElectronContext';
import { listenForNotificationOpen } from '../utils/notificationOpen';
import { useWindowFocus } from './useWindowFocus';
import { FRIEND_REQUEST_TAG_PREFIX } from '../utils/friendRequestAlerts';
import { friendsTabPath } from '../data/friends';
import { logger } from '../utils/logger';
import { playSound as playSoundEffect, stopSound, Sounds, type SoundName } from './useSound';

/** The longest an alert waits for the Do-Not-Disturb settings. */
const SETTINGS_WAIT_MS = 5000;

const NOTIFICATION_SOUND_MAP: Record<string, SoundName> = {
  [NotificationType.CHANNEL_MESSAGE]: Sounds.channelMessage,
  [NotificationType.DIRECT_MESSAGE]: Sounds.directMessage,
  [NotificationType.USER_MENTION]: Sounds.mention,
  [NotificationType.SPECIAL_MENTION]: Sounds.mention,
  [NotificationType.THREAD_REPLY]: Sounds.mention,
};

export interface UseNotificationSideEffectsOptions {
  showDesktopNotifications?: boolean;
  playSound?: boolean;
  onNotificationReceived?: (notification: NewNotificationPayload) => void;
  onNotificationClick?: (notificationId: string) => void;
}

export function useNotificationSideEffects(options: UseNotificationSideEffectsOptions = {}) {
  const {
    showDesktopNotifications = true,
    playSound = true,
    onNotificationReceived,
    onNotificationClick,
  } = options;

  const navigate = useNavigate();
  const location = useLocation();
  const isFocused = useWindowFocus();
  const electronAPI = useElectronAPI();
  const notificationsRef = useRef<Map<string, NewNotificationPayload>>(new Map());

  const queryClient = useQueryClient();
  // Keeps the Do-Not-Disturb settings fetched and current; an alert that beats them waits for them below
  useQuery(notificationsControllerGetSettingsOptions());
  const unmounted = useRef(false);
  useEffect(() => {
    unmounted.current = false;
    return () => {
      unmounted.current = true;
    };
  }, []);

  // Use refs to avoid stale closures in the useServerEvent callback
  const isFocusedRef = useRef(isFocused);
  isFocusedRef.current = isFocused;
  const locationRef = useRef(location);
  locationRef.current = location;

  const navigateToNotification = useCallback(
    (notification: {
      communityId?: string | null;
      channelId?: string | null;
      directMessageGroupId?: string | null;
      parentMessageId?: string | null;
    }) => {
      if (notification.communityId && notification.channelId) {
        // A thread reply is not in the channel's timeline: open its thread
        const parent = notification.parentMessageId;
        const thread = parent ? `?highlight=${parent}&thread=${parent}` : '';
        navigate(`/community/${notification.communityId}/channel/${notification.channelId}${thread}`);
      } else if (notification.directMessageGroupId) {
        navigate(`/direct-messages?group=${notification.directMessageGroupId}`);
      }
    },
    [navigate],
  );

  const handleNotificationClicked = useCallback(
    (notificationId: string) => {
      // Electron reports a click by tag, so a friend request alert (useFriendRequestAlerts) arrives here too
      if (notificationId.startsWith(FRIEND_REQUEST_TAG_PREFIX)) {
        navigate(friendsTabPath('pending'));
        return;
      }
      const notification = notificationsRef.current.get(notificationId);
      if (notification) {
        navigateToNotification(notification);
      }
      onNotificationClick?.(notificationId);
    },
    [navigate, navigateToNotification, onNotificationClick],
  );

  // Subscribe to NEW_NOTIFICATION for side effects
  useServerEvent(ServerEvents.NEW_NOTIFICATION, async (payload: NewNotificationPayload) => {
    logger.dev('[Notifications] New notification received:', payload);

    // Store for later lookup (Electron click)
    notificationsRef.current.set(payload.notificationId, payload);

    // Custom callback
    onNotificationReceived?.(payload);

    // Suppress sound + desktop notification when actively viewing the same channel/DM
    const isViewingContext = () => {
      if (!isFocusedRef.current) return false;
      const { pathname } = locationRef.current;
      if (payload.channelId && payload.communityId) {
        return pathname.includes(`/channel/${payload.channelId}`);
      }
      if (payload.directMessageGroupId) {
        return getActiveDmGroupId() === payload.directMessageGroupId;
      }
      return false;
    };

    if (isViewingContext()) return;

    const data = {
      notificationId: payload.notificationId,
      type: payload.type,
      messageId: payload.messageId,
      channelId: payload.channelId,
      communityId: payload.communityId,
      directMessageGroupId: payload.directMessageGroupId,
      parentMessageId: payload.parentMessageId,
    };
    expectMessageAlert(data);

    // Do-Not-Disturb suppresses sounds + desktop notifications (cache/unread
    // updates in notificationHandlers.ts are unaffected). Settings not loaded yet
    // are not "no DND": wait for them. If they can't be had, show the notification without any sound.
    let timer: ReturnType<typeof setTimeout> | undefined;
    const settings = await Promise.race([
      queryClient.ensureQueryData(notificationsControllerGetSettingsOptions()).catch(() => null),
      new Promise<null>((resolve) => (timer = setTimeout(resolve, SETTINGS_WAIT_MS, null))),
    ]);
    clearTimeout(timer);
    if (settings && isDndActive(settings)) {
      logger.dev('[Notifications] DND active — suppressing side effects');
      dropMessageAlert(payload.notificationId);
      return;
    }
    // While waiting: read elsewhere, opened, or signed out
    if (unmounted.current || isViewingContext() || !isMessageAlertPending(payload.notificationId)) {
      dropMessageAlert(payload.notificationId);
      return;
    }

    const messageText = payload.message ? plainSpanText(payload.message.spans) : undefined;
    const { title, body } = formatNotificationContent({
      type: payload.type,
      authorUsername: payload.author?.username || 'Unknown',
      messageText,
      channelName: payload.channelName ?? undefined,
    });
    // The sound of the notification's type
    const soundName = NOTIFICATION_SOUND_MAP[payload.type] || Sounds.channelMessage;
    const desktop =
      showDesktopNotifications && settings?.desktopEnabled !== false && !isNotificationShown(payload.notificationId);
    const withSound = playSound && !!settings?.playSound;
    if (desktop) markNotificationAsShown(payload.notificationId);

    await raiseMessageAlert({
      title,
      body,
      icon: payload.author?.avatarUrl ?? undefined,
      data,
      desktop,
      playSound: () => playSoundEffect(soundName),
      stopSound: () => stopSound(soundName),
      quiet: !withSound,
      onClick: () => {
        window.focus();
        handleNotificationClicked(payload.notificationId);
      },
    });
  });

  // Read or dismissed, here or on another device: take the alert down
  useServerEvent(ServerEvents.NOTIFICATION_READ, ({ notificationId }: NotificationReadPayload) =>
    closeMessageAlerts((d) => d.notificationId === notificationId),
  );
  useServerEvent(ServerEvents.NOTIFICATION_DISMISSED, ({ notificationId }: NotificationDismissedPayload) =>
    closeMessageAlerts((d) => d.notificationId === notificationId),
  );
  useServerEvent(ServerEvents.NOTIFICATIONS_READ, (read: NotificationsReadPayload) =>
    closeMessageAlerts(
      (d) =>
        read.scope === 'all' ||
        // Reading a channel or DM leaves its thread replies unread (backend markContextNotificationsAsRead)
        (d.type !== NotificationType.THREAD_REPLY &&
          ((read.scope === 'channel' && d.channelId === read.channelId) ||
            (read.scope === 'directMessage' && d.directMessageGroupId === read.directMessageGroupId))),
    ),
  );

  // A click on an alert the service worker shows
  useEffect(() => listenForNotificationOpen((path) => navigate(path)), [navigate]);

  // Electron notification click handler
  useEffect(() => {
    // Null outside Electron.
    if (!electronAPI?.onNotificationClick) return;

    const unsubscribe = electronAPI.onNotificationClick((notificationId: string) => {
      logger.dev('[Notifications] Electron notification clicked:', notificationId);
      handleNotificationClicked(notificationId);
    });

    return () => {
      unsubscribe?.();
    };
  }, [electronAPI, handleNotificationClicked]);

  const requestPermission = useCallback(async () => {
    const { requestNotificationPermission } = await import('../utils/notifications');
    return requestNotificationPermission();
  }, []);

  const checkPermission = useCallback(() => {
    return getNotificationPermission();
  }, []);

  return {
    requestPermission,
    checkPermission,
    navigateToNotification,
  };
}
