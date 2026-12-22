/**
 * OS alerts for incoming friend requests (#1251). The server sends `friendRequestNotify` only when the request
 * deserves an alert; this applies the reader's settings, shows it (utils/friendRequestAlerts.ts), and takes it down
 * once the request has ended or the account leaves.
 * The friend lists themselves are refreshed by friendHandlers.ts in the hub. No in-app row and no sound.
 */
import { useCallback, useEffect, useRef } from 'react';
import { useNavigate } from 'react-router-dom';
import { useQuery, useQueryClient } from '@tanstack/react-query';
import { ServerEvents } from '@semaphore-chat/shared';
import type { FriendRequestNotifyPayload, FriendshipPayload } from '@semaphore-chat/shared';
import { notificationsControllerGetSettingsOptions } from '../api-client/@tanstack/react-query.gen';
import { friendsTabPath, usePendingRequests } from '../data/friends';
import { useServerEvent } from '../socket-hub/useServerEvent';
import { stripBidi } from '../utils/bidi';
import { isDndActive } from '../utils/dnd';
import {
  FRIEND_REQUEST_TAG_PREFIX,
  answerWindowFocusQueries,
  closeFriendRequestAlert,
  closeRaisedFriendRequestAlerts,
  closeRegistrationAlerts,
  isAnotherWindowFocused,
  raiseFriendRequestAlert,
  raisedFriendRequestAlerts,
} from '../utils/friendRequestAlerts';
import { hasFriendRequestEnded, rememberEndedFriendRequest } from '../utils/friendRequestEnded';
import { isNotificationPermissionGranted } from '../utils/notifications';
import { useWindowFocus } from './useWindowFocus';

export function useFriendRequestAlerts(): void {
  const navigate = useNavigate();
  const queryClient = useQueryClient();
  const isFocused = useWindowFocus();
  const isFocusedRef = useRef(isFocused);
  isFocusedRef.current = isFocused;
  // Keeps the settings fetched and current; the alert itself waits for them below
  useQuery(notificationsControllerGetSettingsOptions());
  const { incoming, query: pending } = usePendingRequests();
  const unmounted = useRef(false);

  useEffect(() => {
    unmounted.current = false;
    const stopAnswering = answerWindowFocusQueries();
    // Signed out or switched account: these were that account's
    return () => {
      unmounted.current = true;
      stopAnswering();
      void closeRaisedFriendRequestAlerts();
    };
  }, []);

  const end = useCallback((friendshipId: string) => {
    rememberEndedFriendRequest(friendshipId);
    closeFriendRequestAlert(friendshipId);
  }, []);

  useServerEvent(ServerEvents.FRIEND_REQUEST_NOTIFY, async (payload: FriendRequestNotifyPayload) => {
    const { friendshipId, sender } = payload;
    if (hasFriendRequestEnded(friendshipId) || isFocusedRef.current) return;
    // Not loaded yet is not "no Do Not Disturb": wait, and stay quiet if they can't be had
    const settings = await queryClient.ensureQueryData(notificationsControllerGetSettingsOptions()).catch(() => null);
    if (
      !settings ||
      !settings.desktopEnabled ||
      settings.friendRequestNotifications === false ||
      isDndActive(settings)
    ) {
      return;
    }
    if (!isNotificationPermissionGranted() || (await isAnotherWindowFocused())) return;
    if (unmounted.current || isFocusedRef.current || hasFriendRequestEnded(friendshipId)) return;

    await raiseFriendRequestAlert({
      friendshipId,
      senderId: sender.id,
      name: stripBidi(sender.displayName ?? '') || stripBidi(sender.username),
      onClick: () => {
        window.focus();
        navigate(friendsTabPath('pending'));
      },
    });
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
    for (const [friendshipId, at] of raisedFriendRequestAlerts()) {
      if (!listed.has(friendshipId) && at <= listedAt) end(friendshipId);
    }
    void closeRegistrationAlerts((n) => {
      const sentAt = (n.data as { sentAt?: number } | null)?.sentAt ?? 0;
      return !listed.has(n.tag.slice(FRIEND_REQUEST_TAG_PREFIX.length)) && sentAt <= listedAt;
    });
    // `incoming` is read with the timestamp of the answer it came from
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [listedAt, end]);

  // A push that was late (this browser was offline) can arrive for a request that ended: ask again on focus
  const { refetch } = pending;
  useEffect(() => {
    const onFocus = () => void refetch({ cancelRefetch: false });
    window.addEventListener('focus', onFocus);
    return () => window.removeEventListener('focus', onFocus);
  }, [refetch]);
}
