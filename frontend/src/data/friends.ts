/**
 * The Friends page's data (#848 C4, I3): your friends with their presence, the requests waiting on you and on them,
 * the people you blocked, a people search that says where you stand with each match, and the actions on all of them.
 *
 * The queries are the old shell's (`friendsControllerGetFriends`, `GetPendingRequests`, `userControllerGetBlockedUsers`)
 * with the same keys, so the socket handlers' invalidation (`friendHandlers`) keeps both shells live. Presence is the
 * bulk presence query (`useBulkPresence`): online, away (online and idle) or offline. An idle friend stays online,
 * as the Online tab and the online count count them.
 *
 * Blocking a friend, or someone with a request either way, also ends the friendship or the request on the server, in
 * one call: the page only blocks.
 *
 * Headless: no UI imports (see the `src/data` lint block in eslint.config.js).
 */
import { useCallback, useMemo, useState } from 'react';
import { useMutation, useQuery, useQueryClient, type UseQueryResult } from '@tanstack/react-query';
import {
  friendsControllerAcceptFriendRequestMutation,
  friendsControllerCancelFriendRequestMutation,
  friendsControllerDeclineFriendRequestMutation,
  friendsControllerGetFriendsOptions,
  friendsControllerGetPendingRequestsOptions,
  friendsControllerRemoveFriendMutation,
  friendsControllerSendFriendRequestMutation,
  userControllerBlockUserMutation,
  userControllerGetBlockedUsersOptions,
  userControllerSearchUsersOptions,
  userControllerUnblockUserMutation,
} from '../api-client/@tanstack/react-query.gen';
import type {
  FriendListItemDto,
  FriendshipWithUsersDto,
  PendingRequestsDto,
  UserControllerSearchUsersData,
  UserEntity,
} from '../api-client/types.gen';
import { useCurrentUser } from '../hooks/useCurrentUser';
import { useDebounce } from '../hooks/useDebounce';
import { invalidateBlockedQueries, invalidateFriendQueries } from '../utils/queryInvalidation';
import { useBulkPresence } from './members';
import { presenceOf, type UserPresence } from './presence';

// ── Routes ──────────────────────────────────────────────────────────────────

/** The Friends page: the same path in both shells. */
export const FRIENDS_PATH = '/friends';
export const FRIENDS_TAB_PARAM = 'tab';
export const FRIENDS_ADD_PARAM = 'add';

export type FriendsTab = 'online' | 'all' | 'pending' | 'blocked';
export const FRIENDS_TABS: readonly FriendsTab[] = ['online', 'all', 'pending', 'blocked'];

export interface FriendsView {
  tab: FriendsTab;
  /** Add friend is open: no tab is current. */
  adding: boolean;
}

/** What `?tab=` and `?add=` ask for; Online when the tab is missing or unknown. Pure. */
export function friendsViewFromSearch(search: string): FriendsView {
  const params = new URLSearchParams(search);
  const asked = params.get(FRIENDS_TAB_PARAM);
  const tab = FRIENDS_TABS.find((candidate) => candidate === asked) ?? 'online';
  return { tab, adding: params.get(FRIENDS_ADD_PARAM) === '1' };
}

/** A tab's path (Online is the bare path). Pure. */
export function friendsTabPath(tab: FriendsTab): string {
  return tab === 'online' ? FRIENDS_PATH : `${FRIENDS_PATH}?${FRIENDS_TAB_PARAM}=${tab}`;
}

/** Add friend's path. Pure. */
export const FRIENDS_ADD_PATH = `${FRIENDS_PATH}?${FRIENDS_ADD_PARAM}=1`;

// ── Shapes ──────────────────────────────────────────────────────────────────

export interface FriendPerson {
  id: string;
  /** The display name, else the username. */
  name: string;
  username: string;
  /** A file id, read through `useAuthenticatedImage`. */
  avatarFileId: string | null;
  /** What they said about themselves ("painting minis"); null when nothing. */
  statusText: string | null;
  lastSeen: string | null;
}

export interface Friend extends FriendPerson {
  friendshipId: string;
  /** Online or away (idle is still online): stays in the Online tab and the online count. */
  online: boolean;
  presence: UserPresence;
}

export interface FriendRequest {
  friendshipId: string;
  person: FriendPerson;
  /** When it was sent. */
  at: string;
}

export interface PendingLists {
  incoming: FriendRequest[];
  sent: FriendRequest[];
}

/** Where you stand with someone a search found. */
export type Relationship = 'none' | 'friends' | 'sent' | 'received' | 'blocked';

export interface FriendMatch {
  person: FriendPerson;
  relationship: Relationship;
  /** The request's id for `received` (Accept) and `sent`; the friendship's for `friends`. */
  friendshipId: string | null;
}

type UserLike = Pick<UserEntity, 'id' | 'username'> & Partial<Pick<UserEntity, 'displayName' | 'avatarUrl' | 'status' | 'lastSeen'>>;

const text = (value: string | null | undefined): string | null => (value === null || value === undefined || value.trim() === '' ? null : value.trim());

/** The public fields a row shows, one by one. Pure. */
export function toFriendPerson(user: UserLike): FriendPerson {
  return {
    id: user.id,
    name: text(user.displayName) ?? user.username,
    username: user.username,
    avatarFileId: user.avatarUrl ?? null,
    statusText: text(user.status),
    lastSeen: user.lastSeen ?? null,
  };
}

const byName = (a: FriendPerson, b: FriendPerson) => a.name.localeCompare(b.name, undefined, { sensitivity: 'base' });

/** Friends with their presence, online first, then by name. Pure. */
export function toFriends(
  list: readonly FriendListItemDto[],
  presence: Readonly<Record<string, boolean>>,
  idleUserIds?: readonly string[],
): Friend[] {
  return list
    .map((item) => {
      const online = presence[item.id] === true;
      const presenceValue = presenceOf(online, online && idleUserIds?.includes(item.id) === true);
      return { ...toFriendPerson(item), friendshipId: item.friendshipId, online, presence: presenceValue };
    })
    .sort((a, b) => Number(b.online) - Number(a.online) || byName(a, b));
}

const newestFirst = (a: FriendRequest, b: FriendRequest) => b.at.localeCompare(a.at);

/** Incoming (from userA, the sender) and sent (to userB) requests, newest first. Pure. */
export function toPendingLists(pending: PendingRequestsDto | undefined): PendingLists {
  const request = (friendship: FriendshipWithUsersDto, other: UserEntity): FriendRequest => ({
    friendshipId: friendship.id,
    person: toFriendPerson(other),
    at: friendship.createdAt,
  });
  return {
    incoming: (pending?.received ?? []).map((friendship) => request(friendship, friendship.userA)).sort(newestFirst),
    sent: (pending?.sent ?? []).map((friendship) => request(friendship, friendship.userB)).sort(newestFirst),
  };
}

/** Whether someone's name or username contains the filter (any case); an empty filter keeps everyone. Pure. */
export function matchesFilter(person: FriendPerson, filter: string): boolean {
  const needle = filter.trim().toLocaleLowerCase();
  if (needle === '') return true;
  return person.name.toLocaleLowerCase().includes(needle) || person.username.toLocaleLowerCase().includes(needle);
}

/** Where you stand with each person you know, by user id. Blocked wins over a friendship the server is ending. Pure. */
export function relationships(
  friends: readonly Friend[],
  pending: PendingLists,
  blocked: readonly FriendPerson[],
): Map<string, { relationship: Relationship; friendshipId: string | null }> {
  const map = new Map<string, { relationship: Relationship; friendshipId: string | null }>();
  for (const friend of friends) map.set(friend.id, { relationship: 'friends', friendshipId: friend.friendshipId });
  for (const request of pending.sent) map.set(request.person.id, { relationship: 'sent', friendshipId: request.friendshipId });
  for (const request of pending.incoming) map.set(request.person.id, { relationship: 'received', friendshipId: request.friendshipId });
  for (const person of blocked) map.set(person.id, { relationship: 'blocked', friendshipId: null });
  return map;
}

const MINUTE = 60_000;
const DAY = 24 * 60 * MINUTE;

/** When a request was sent, in days: "today", "yesterday", "3 days ago", then the date. Pure. */
export function requestWhen(iso: string, now: number, locale?: string): string {
  const at = new Date(iso);
  if (Number.isNaN(at.getTime())) return '';
  const startOf = (time: number) => {
    const day = new Date(time);
    day.setHours(0, 0, 0, 0);
    return day.getTime();
  };
  const days = Math.round((startOf(now) - startOf(at.getTime())) / DAY);
  if (days <= 0) return 'today';
  if (days === 1) return 'yesterday';
  if (days < 30) return `${days} days ago`;
  return at.toLocaleDateString(locale, { day: 'numeric', month: 'short', year: 'numeric' });
}

// ── Queries ─────────────────────────────────────────────────────────────────

/** Your friends with presence; `online` counts the online ones (idle included). */
export function useFriends(enabled = true) {
  const query = useQuery({ ...friendsControllerGetFriendsOptions(), enabled });
  const presence = useBulkPresence(enabled);
  const map = presence.data?.presence;
  const idleUserIds = presence.data?.idleUserIds;
  const friends = useMemo(() => toFriends(query.data ?? [], map ?? {}, idleUserIds), [query.data, map, idleUserIds]);
  const online = useMemo(() => friends.filter((friend) => friend.online).length, [friends]);
  // The kit's load state reads the query; its error type is the generated client's, not `Error`.
  return { friends, online, query: query as UseQueryResult<FriendListItemDto[]> };
}

/** The requests waiting on you (incoming) and on them (sent). */
export function usePendingRequests(enabled = true) {
  const query = useQuery({ ...friendsControllerGetPendingRequestsOptions(), enabled });
  const lists = useMemo(() => toPendingLists(query.data), [query.data]);
  return { ...lists, query: query as UseQueryResult<PendingRequestsDto> };
}

/** The people you blocked, by name. */
export function useBlockedUsers(enabled = true) {
  const query = useQuery({ ...userControllerGetBlockedUsersOptions(), enabled });
  const blocked = useMemo(() => (query.data ?? []).map(toFriendPerson).sort(byName), [query.data]);
  return { blocked, query: query as UseQueryResult<UserEntity[]> };
}

/** The inbox's Friends entry: how many friends are online and how many requests wait on you. */
export function useFriendsSummary(): { online: number; incoming: number } {
  const { online } = useFriends();
  const { incoming } = usePendingRequests();
  return { online, incoming: incoming.length };
}

// ── Actions ─────────────────────────────────────────────────────────────────

export interface FriendActions {
  send(userId: string): Promise<void>;
  accept(friendshipId: string): Promise<void>;
  decline(friendshipId: string): Promise<void>;
  cancel(friendshipId: string): Promise<void>;
  remove(friendshipId: string): Promise<void>;
  /** Also ends a friendship or request with them (the server does it in the same call). */
  block(userId: string): Promise<void>;
  unblock(userId: string): Promise<void>;
}

/** Each action resolves once done and rejects on failure; every one refreshes the lists it touched. */
export function useFriendActions(): FriendActions {
  const queryClient = useQueryClient();
  const onFriends = () => invalidateFriendQueries(queryClient);
  const onBlock = () => {
    invalidateFriendQueries(queryClient);
    invalidateBlockedQueries(queryClient);
  };
  const send = useMutation({ ...friendsControllerSendFriendRequestMutation(), onSettled: onFriends });
  const accept = useMutation({ ...friendsControllerAcceptFriendRequestMutation(), onSettled: onFriends });
  const decline = useMutation({ ...friendsControllerDeclineFriendRequestMutation(), onSettled: onFriends });
  const cancel = useMutation({ ...friendsControllerCancelFriendRequestMutation(), onSettled: onFriends });
  const remove = useMutation({ ...friendsControllerRemoveFriendMutation(), onSettled: onFriends });
  const block = useMutation({ ...userControllerBlockUserMutation(), onSettled: onBlock });
  const unblock = useMutation({ ...userControllerUnblockUserMutation(), onSettled: onBlock });
  const sendAsync = send.mutateAsync;
  const acceptAsync = accept.mutateAsync;
  const declineAsync = decline.mutateAsync;
  const cancelAsync = cancel.mutateAsync;
  const removeAsync = remove.mutateAsync;
  const blockAsync = block.mutateAsync;
  const unblockAsync = unblock.mutateAsync;
  return useMemo(
    () => ({
      send: async (userId) => void (await sendAsync({ path: { userId } })),
      accept: async (id) => void (await acceptAsync({ path: { id } })),
      decline: async (id) => void (await declineAsync({ path: { id } })),
      cancel: async (id) => void (await cancelAsync({ path: { id } })),
      remove: async (id) => void (await removeAsync({ path: { id } })),
      block: async (userId) => void (await blockAsync({ path: { userId } })),
      unblock: async (userId) => void (await unblockAsync({ path: { userId } })),
    }),
    [sendAsync, acceptAsync, declineAsync, cancelAsync, removeAsync, blockAsync, unblockAsync],
  );
}

// ── Add friend's search ─────────────────────────────────────────────────────

export const FRIEND_SEARCH_DELAY_MS = 300;
export const FRIEND_SEARCH_LIMIT = 25;

export type FriendSearchStatus = 'idle' | 'loading' | 'ready' | 'error';

/**
 * Add friend's search: the instance's people matching the text (you left out), each with where you stand with them.
 * A search that already has results keeps them while it refreshes; only no data yet is loading.
 */
export function useFriendSearch(known: ReturnType<typeof relationships>) {
  const [textValue, setText] = useState('');
  const query = textValue.trim();
  const debounced = useDebounce(query, FRIEND_SEARCH_DELAY_MS);
  const { user } = useCurrentUser();
  const search = useQuery({
    // The generated spec marks `communityId` as required, but the backend treats it as optional (instance-wide).
    ...userControllerSearchUsersOptions({ query: { q: debounced, limit: FRIEND_SEARCH_LIMIT } as UserControllerSearchUsersData['query'] }),
    enabled: debounced.length >= 1,
  });
  const me = user?.id;
  const matches = useMemo<FriendMatch[]>(
    () =>
      (search.data ?? [])
        .filter((found) => found.id !== me)
        .map((found) => {
          const where = known.get(found.id);
          return { person: toFriendPerson(found), relationship: where?.relationship ?? 'none', friendshipId: where?.friendshipId ?? null };
        }),
    [search.data, me, known],
  );
  let status: FriendSearchStatus;
  if (query === '') status = 'idle';
  else if (query !== debounced || search.isPending) status = 'loading';
  else status = search.isError ? 'error' : 'ready';
  const { refetch } = search;
  const retry = useCallback(() => void refetch(), [refetch]);
  return { text: textValue, setText, status, matches, retry };
}
