import type { QueryClient } from '@tanstack/react-query';
import {
  notificationsControllerGetNotificationsQueryKey,
  notificationsControllerGetUnreadCountQueryKey,
} from '../../api-client/@tanstack/react-query.gen';

/** Quiet time that ends a burst: short enough that one event feels immediate. */
export const NOTIFICATIONS_REFETCH_DELAY_MS = 100;
/** A burst that never pauses still refetches this often. */
export const NOTIFICATIONS_REFETCH_MAX_WAIT_MS = 1_000;

interface PendingRefetch {
  timer: ReturnType<typeof setTimeout>;
  /** When the burst's first event arrived. */
  since: number;
}

const pending = new WeakMap<QueryClient, PendingRefetch>();

/** Drop a pending refetch (the session ended). */
export function cancelNotificationsRefetch(queryClient: QueryClient): void {
  clearTimeout(pending.get(queryClient)?.timer);
  pending.delete(queryClient);
}

/** Refetch the notification list and unread badge once per burst of calls. */
export function scheduleNotificationsRefetch(queryClient: QueryClient): void {
  const since = pending.get(queryClient)?.since ?? Date.now();
  cancelNotificationsRefetch(queryClient);
  const delay = Math.max(
    0,
    Math.min(NOTIFICATIONS_REFETCH_DELAY_MS, since + NOTIFICATIONS_REFETCH_MAX_WAIT_MS - Date.now()),
  );
  const timer = setTimeout(() => {
    pending.delete(queryClient);
    void queryClient.invalidateQueries({
      queryKey: notificationsControllerGetNotificationsQueryKey(),
    });
    void queryClient.invalidateQueries({
      queryKey: notificationsControllerGetUnreadCountQueryKey(),
    });
  }, delay);
  pending.set(queryClient, { timer, since });
}
