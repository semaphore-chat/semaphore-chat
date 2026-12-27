/**
 * The reader's signed-in sessions (Settings > Sessions): the list, signing one out, and
 * signing out every other one.
 *
 * Signing out everywhere else also ends every push subscription on the server, this device's too, so `revokeOthers`
 * re-subscribes this device's existing subscription afterwards (best effort, and only one that is this user's).
 *
 * Headless: no UI imports (see the `src/data` lint block in eslint.config.js).
 */
import { useCallback } from 'react';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import {
  authControllerGetSessionsOptions,
  authControllerRevokeAllOtherSessionsMutation,
  authControllerRevokeSessionMutation,
  pushNotificationsControllerSubscribeMutation,
} from '../api-client/@tanstack/react-query.gen';
import type { SessionInfoDto } from '../api-client/types.gen';
import {
  extractSubscriptionData,
  getCurrentPushSubscription,
  hasNotificationPermission,
  isPushSupported,
} from '../utils/pushSubscription';
import { mayClaimPushSubscription } from '../utils/pushSession';
import { getAccessTokenUserId } from '../utils/tokenService';
import { logger } from '../utils/logger';
import { byOperation } from '../utils/operationKey';

export type { SessionInfoDto as SessionInfo } from '../api-client/types.gen';

export interface Sessions {
  /** Every session, this device's included (`isCurrent`). Empty while loading. */
  sessions: SessionInfoDto[];
  /** The sessions other than this device's. */
  otherCount: number;
  loading: boolean;
  error: boolean;
  /** Asking again after an error: the section shows its loading state, not the error. */
  retrying: boolean;
  refetch(): void;
  /** Asks again; resolves with the new list, or null when that failed. */
  fetchNow(): Promise<SessionInfoDto[] | null>;
  /** Signs one session out. Rejects when the server refuses. */
  revoke(sessionId: string): Promise<void>;
  /** Signs out every session but this one; resolves with the server's message. Rejects when the server refuses. */
  revokeOthers(): Promise<string>;
  revokingOthers: boolean;
}

/** `enabled: false` asks for nothing: for a caller that has no use for the list yet. */
export function useSessions({ enabled = true }: { enabled?: boolean } = {}): Sessions {
  const queryClient = useQueryClient();
  const { data, isLoading, isError, isFetching, refetch } = useQuery({
    ...authControllerGetSessionsOptions(),
    enabled,
  });
  const invalidate = useCallback(
    () => queryClient.invalidateQueries({ queryKey: byOperation('authControllerGetSessions') }),
    [queryClient],
  );
  const { mutateAsync: revokeSession } = useMutation({
    ...authControllerRevokeSessionMutation(),
    // Not awaited: the request is gone, so the caller and its spinner must not wait for the list refetch.
    onSuccess: () => {
      void invalidate();
    },
  });
  const { mutateAsync: revokeAll, isPending: revokingOthers } = useMutation({
    ...authControllerRevokeAllOtherSessionsMutation(),
    onSuccess: () => {
      void invalidate();
    },
  });
  const { mutateAsync: subscribePush } = useMutation(pushNotificationsControllerSubscribeMutation());

  const revoke = useCallback(
    async (sessionId: string) => {
      await revokeSession({ path: { sessionId } });
    },
    [revokeSession],
  );

  const revokeOthers = useCallback(async () => {
    const result = await revokeAll({});
    // The server ended every push subscription with them; this device stays. Re-subscribe without being
    // awaited: the answer is the server's message, so the dialog must close even if the service worker's
    // `ready` never settles. The request order stays DELETE then subscribe.
    void (async () => {
      try {
        if (isPushSupported() && hasNotificationPermission()) {
          const subscription = await getCurrentPushSubscription();
          if (subscription && (await mayClaimPushSubscription(getAccessTokenUserId()))) {
            await subscribePush({ body: extractSubscriptionData(subscription) });
          }
        }
      } catch (err) {
        logger.warn('Could not keep push on this device:', err);
      }
    })();
    return result.message;
  }, [revokeAll, subscribePush]);

  const sessions = data ?? [];
  return {
    sessions,
    otherCount: sessions.filter((session) => !session.isCurrent).length,
    loading: isLoading,
    error: isError,
    retrying: isError && isFetching,
    refetch: () => void refetch(),
    fetchNow: () => refetch().then((result) => (result.isError ? null : (result.data ?? null))),
    revoke,
    revokeOthers,
    revokingOthers,
  };
}
