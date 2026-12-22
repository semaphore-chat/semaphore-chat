/**
 * OS alerts for incoming friend requests (#1251). The server sends `friendRequestNotify` only when the request
 * deserves an alert; this applies the reader's settings, shows it, and takes it down once the request has ended.
 * The friend lists themselves are refreshed by friendHandlers.ts in the hub. No in-app row and no sound.
 */
import { useCallback, useEffect, useRef } from 'react';
import { useNavigate } from 'react-router-dom';
import { useQuery } from '@tanstack/react-query';
import { ServerEvents, friendRequestPushTag } from '@semaphore-chat/shared';
import type { FriendRequestNotifyPayload, FriendshipPayload } from '@semaphore-chat/shared';
import { notificationsControllerGetSettingsOptions } from '../api-client/@tanstack/react-query.gen';
import { friendsTabPath, usePendingRequests } from '../data/friends';
import { useServerEvent } from '../socket-hub/useServerEvent';
import { stripBidi } from '../utils/bidi';
import { isDndActive } from '../utils/dnd';
import { hasFriendRequestEnded, rememberEndedFriendRequest } from '../utils/friendRequestEnded';
import { clearNotificationsByTag, isNotificationPermissionGranted, showNotification } from '../utils/notifications';
import { useWindowFocus } from './useWindowFocus';

export const FRIEND_REQUEST_TAG_PREFIX = friendRequestPushTag('');

/** Closes the friend request notifications the service worker raised (a push) that `matches` picks. */
async function closePushedNotifications(matches: (notification: Notification) => boolean): Promise<void> {
  try {
    const registration = await navigator.serviceWorker?.getRegistration();
    const open = (await registration?.getNotifications?.()) ?? [];
    open.filter((n) => n.tag.startsWith(FRIEND_REQUEST_TAG_PREFIX) && matches(n)).forEach((n) => n.close());
  } catch {
    // Best effort: an alert that stays is taken down by a click.
  }
}

export function useFriendRequestAlerts(): void {
  const navigate = useNavigate();
  const isFocused = useWindowFocus();
  const { data: settings } = useQuery(notificationsControllerGetSettingsOptions());
  const { incoming, query: pending } = usePendingRequests();
  /** The alerts this tab raised, by friendship id. `notification` is null in Electron, which closes by tag. */
  const raised = useRef(new Map<string, { at: number; notification: Notification | null }>());

  const end = useCallback((friendshipId: string) => {
    rememberEndedFriendRequest(friendshipId);
    const tag = friendRequestPushTag(friendshipId);
    raised.current.get(friendshipId)?.notification?.close();
    raised.current.delete(friendshipId);
    clearNotificationsByTag(tag);
    void closePushedNotifications((n) => n.tag === tag);
  }, []);

  useServerEvent(ServerEvents.FRIEND_REQUEST_NOTIFY, async (payload: FriendRequestNotifyPayload) => {
    const { friendshipId, sender } = payload;
    if (hasFriendRequestEnded(friendshipId) || isFocused) return;
    if (
      settings &&
      (!settings.desktopEnabled || settings.friendRequestNotifications === false || isDndActive(settings))
    ) {
      return;
    }
    if (!isNotificationPermissionGranted()) return;

    const notification = await showNotification({
      title: stripBidi(sender.displayName ?? '') || stripBidi(sender.username),
      body: 'Sent you a friend request',
      tag: friendRequestPushTag(friendshipId),
      silent: true,
      onClick: () => {
        window.focus();
        navigate(friendsTabPath('pending'));
      },
    });
    raised.current.set(friendshipId, { at: Date.now(), notification });
    if (hasFriendRequestEnded(friendshipId)) end(friendshipId);
  });

  const onEnded = (payload: FriendshipPayload) => end(payload.friendshipId);
  useServerEvent(ServerEvents.FRIEND_REQUEST_ACCEPTED, onEnded);
  useServerEvent(ServerEvents.FRIEND_REQUEST_DECLINED, onEnded);
  useServerEvent(ServerEvents.FRIEND_REQUEST_CANCELLED, onEnded);

  // An end missed while disconnected or closed: the list no longer holds the request. Only alerts older than the
  // list count, so a list fetched before a request cannot take its alert down.
  const listedAt = pending.data ? pending.dataUpdatedAt : 0;
  useEffect(() => {
    if (!listedAt) return;
    const listed = new Set(incoming.map((request) => request.friendshipId));
    for (const [friendshipId, alert] of raised.current) {
      if (!listed.has(friendshipId) && alert.at <= listedAt) end(friendshipId);
    }
    void closePushedNotifications((n) => {
      const sentAt = (n.data as { sentAt?: number } | null)?.sentAt ?? 0;
      return !listed.has(n.tag.slice(FRIEND_REQUEST_TAG_PREFIX.length)) && sentAt <= listedAt;
    });
    // `incoming` is read with the timestamp of the answer it came from
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [listedAt, end]);
}
