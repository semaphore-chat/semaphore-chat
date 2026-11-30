/**
 * A person's public profile for the new shell's profile Sheet and the 1:1 conversation's right island (#848 C4, U2):
 * the profile itself, your friendship with them, and opening a conversation with them.
 *
 * Only public fields leave this module. The server already leaves private ones out of `UserEntity` (the Sensitive
 * User Fields Policy); `toPublicProfile` copies the fields a profile shows one by one as a second guard, so a field
 * the server sent by mistake can never reach the screen.
 *
 * Headless: no UI imports (see the `src/data` lint block in eslint.config.js).
 */
import { useCallback } from 'react';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import {
  directMessagesControllerCreateDmGroupMutation,
  friendsControllerAcceptFriendRequestMutation,
  friendsControllerCancelFriendRequestMutation,
  friendsControllerGetFriendshipStatusOptions,
  friendsControllerSendFriendRequestMutation,
  presenceControllerGetUserPresenceOptions,
  userControllerGetUserByIdOptions,
} from '../api-client/@tanstack/react-query.gen';
import type { FriendshipStatusDto } from '../api-client/types.gen';
import { useCurrentUser } from '../hooks/useCurrentUser';
import { getHttpStatus } from '../utils/httpError';
import { invalidateDmGroupQueries, invalidateFriendQueries } from '../utils/queryInvalidation';

export interface PublicProfile {
  id: string;
  username: string;
  /** The display name, or the username when there is none: what the profile is titled. */
  name: string;
  /** Their own display name, if they set one. */
  displayName: string | null;
  /** File ids, read through `useAuthenticatedImage`. */
  avatarFileId: string | null;
  bannerFileId: string | null;
  bio: string | null;
  status: string | null;
}

interface ProfileSource {
  id: string;
  username: string;
  displayName?: string | null;
  avatarUrl?: string | null;
  bannerUrl?: string | null;
  bio?: string | null;
  status?: string | null;
}

const text = (value: string | null | undefined): string | null => (value === null || value === undefined || value.trim() === '' ? null : value);

/** The public part of a user, field by field (never a spread: see the module comment). */
export function toPublicProfile(user: ProfileSource): PublicProfile {
  const displayName = text(user.displayName);
  return {
    id: user.id,
    username: user.username,
    name: displayName ?? user.username,
    displayName,
    avatarFileId: text(user.avatarUrl),
    bannerFileId: text(user.bannerUrl),
    bio: text(user.bio),
    status: text(user.status),
  };
}

export type ProfileLoad =
  | { state: 'loading' }
  | { state: 'notFound' }
  | { state: 'error'; retry(): void }
  | { state: 'ready'; profile: PublicProfile; own: boolean };

/** A person's profile by id. A cached profile still shows while a refetch fails. */
export function useProfile(userId: string | null): ProfileLoad {
  const { user: me } = useCurrentUser();
  const query = useQuery({
    ...userControllerGetUserByIdOptions({ path: { id: userId ?? '' } }),
    enabled: userId !== null && userId !== '',
  });
  const { refetch } = query;
  const retry = useCallback(() => void refetch(), [refetch]);
  if (query.data !== undefined) return { state: 'ready', profile: toPublicProfile(query.data), own: me?.id === query.data.id };
  if (query.isError) {
    const status = getHttpStatus(query.error);
    // 400: not a user id at all (the server checks it is a UUID).
    return status === 404 || status === 400 ? { state: 'notFound' } : { state: 'error', retry };
  }
  return { state: 'loading' };
}

/**
 * Your friendship with someone, as the profile's button shows it:
 * - `none`: Add friend;
 * - `sent`: your request waits for them (Cancel);
 * - `received`: their request waits for you (Accept);
 * - `friends`;
 * - `unavailable`: loading, failed, or blocked: no button.
 */
export type FriendState = 'none' | 'sent' | 'received' | 'friends' | 'unavailable';

export function friendState(status: FriendshipStatusDto | undefined): FriendState {
  if (status === undefined) return 'unavailable';
  if (status.status === null) return 'none';
  if (status.status === 'ACCEPTED') return 'friends';
  if (status.status === 'PENDING') return status.direction === 'received' ? 'received' : 'sent';
  return 'unavailable';
}

export interface Friendship {
  state: FriendState;
  /** A request is on its way to the server. */
  busy: boolean;
  /** Sends a request, accepts theirs or cancels yours, by `state`. Rejects when the server refuses. */
  act(): Promise<void>;
}

/** Your friendship with `userId`; `enabled` false (your own profile) asks nothing. */
export function useFriendship(userId: string, enabled: boolean): Friendship {
  const queryClient = useQueryClient();
  const status = useQuery({ ...friendsControllerGetFriendshipStatusOptions({ path: { userId } }), enabled });
  const onSettled = () => invalidateFriendQueries(queryClient);
  const send = useMutation({ ...friendsControllerSendFriendRequestMutation(), onSettled });
  const accept = useMutation({ ...friendsControllerAcceptFriendRequestMutation(), onSettled });
  const cancel = useMutation({ ...friendsControllerCancelFriendRequestMutation(), onSettled });
  const state = enabled ? friendState(status.data) : 'unavailable';
  const friendshipId = status.data?.friendshipId ?? null;
  const act = useCallback(async () => {
    if (state === 'none') await send.mutateAsync({ path: { userId } });
    else if (state === 'received' && friendshipId !== null) await accept.mutateAsync({ path: { id: friendshipId } });
    else if (state === 'sent' && friendshipId !== null) await cancel.mutateAsync({ path: { id: friendshipId } });
  }, [state, friendshipId, userId, send, accept, cancel]);
  return { state, busy: send.isPending || accept.isPending || cancel.isPending, act };
}

/** Opens (or starts) the 1:1 conversation with someone: resolves to its id. */
export function useStartConversation(): { start(userId: string): Promise<string>; starting: boolean } {
  const queryClient = useQueryClient();
  const mutation = useMutation({
    ...directMessagesControllerCreateDmGroupMutation(),
    onSuccess: () => invalidateDmGroupQueries(queryClient),
  });
  const { mutateAsync } = mutation;
  const start = useCallback(
    async (userId: string) => (await mutateAsync({ body: { userIds: [userId], isGroup: false } })).id,
    [mutateAsync],
  );
  return { start, starting: mutation.isPending };
}

/** Whether someone is online, for their profile's avatar; undefined while unknown. Live through the presence handlers. */
export function useOnline(userId: string, enabled: boolean): boolean | undefined {
  const query = useQuery({ ...presenceControllerGetUserPresenceOptions({ path: { userId } }), enabled: enabled && userId !== '', staleTime: 60_000 });
  return query.data?.isOnline;
}
