/**
 * Community members as both shells list them: the paginated membership
 * query (the key `communityMembersQueryKey` that the community socket
 * handlers keep live), the display role, and online state from the bulk
 * presence query (patched in place by `presenceHandlers`).
 *
 * Bulk presence (every visible online user) rather than one presence query per
 * list of ids: the per-ids endpoint reads at most 200 ids, so members past the
 * 200th always showed offline after "Show more" (design F4).
 *
 * The community-wide online count comes from the community presence endpoint
 * (`useCommunityPresence`), so "N online" is right before every page is
 * loaded; the loaded pages still decide which rows show as online, and the
 * count falls back to them when the endpoint is missing (an older backend).
 *
 * Headless: no UI imports (see the `src/data` lint block in eslint.config.js).
 */
import { useCallback, useMemo, useRef } from 'react';
import { useInfiniteQuery, useQueries, useQuery, type UseQueryResult } from '@tanstack/react-query';
import {
  channelMembershipControllerFindAllForChannelOptions,
  membershipControllerFindOneOptions,
  presenceControllerGetBulkPresenceOptions,
  presenceControllerGetCommunityPresenceOptions,
  voicePresenceControllerGetChannelPresenceOptions,
} from '../api-client/@tanstack/react-query.gen';
import { membershipControllerFindAllForCommunity, membershipControllerFindViewersForChannel } from '../api-client/sdk.gen';
import type { MembershipResponseDto, PaginatedMembershipsResponseDto, RoleDto } from '../api-client/types.gen';
import { channelViewersQueryKey, communityMembersQueryKey, MEMBER_LIST_PAGE_SIZE } from '../utils/membershipQueryKeys';
import { getHttpStatus } from '../utils/httpError';
import { useChannelPermissions } from '../hooks/useChannelPermissions';
import { useVoiceConnection } from '../hooks/useVoiceConnection';
import { useCommunityChannels, type QueryStatus } from './channels';
import { presenceOf, type UserPresence } from './presence';

export interface MemberDisplayRole {
  id: string;
  name: string;
  position: number;
}

/** Compare two display roles by content (computeDisplayRole builds a fresh object each time). */
export function sameDisplayRole(a?: MemberDisplayRole, b?: MemberDisplayRole): boolean {
  if (a === b) return true;
  if (!a || !b) return false;
  return a.id === b.id && a.name === b.name && a.position === b.position;
}

/**
 * A member's "display role": the role with the lowest position (highest
 * priority), excluding the default "Member" role (the catch-all).
 */
export function computeDisplayRole(roles?: RoleDto[]): MemberDisplayRole | undefined {
  if (!roles || roles.length === 0) return undefined;
  const nonMemberRoles = roles.filter((r) => !(r.isDefault && r.name === 'Member'));
  if (nonMemberRoles.length === 0) return undefined;
  const bestRole = nonMemberRoles.reduce((best, role) => (role.position < best.position ? role : best));
  return { id: bestRole.id, name: bestRole.name, position: bestRole.position };
}

/**
 * The profile's "Roles": every role but the default Member one, highest (lowest position) first, as Discord's profile
 * lists them. Equal positions keep the server's order.
 */
export function profileRoles(roles?: readonly RoleDto[]): string[] {
  if (!roles) return [];
  return roles
    .filter((r) => !(r.isDefault && r.name === 'Member'))
    .map((r, index) => ({ r, index }))
    .sort((a, b) => a.r.position - b.r.position || a.index - b.index)
    .map(({ r }) => r.name);
}

/** "Mar 14, 2025": the profile's "Member since". Empty for a date it can't read. */
export function memberSince(iso: string, locale?: string): string {
  const at = new Date(iso);
  if (Number.isNaN(at.getTime())) return '';
  return at.toLocaleDateString(locale, { day: 'numeric', month: 'short', year: 'numeric' });
}

export interface ProfileMembership {
  roles: string[];
  /** "Mar 14, 2025", or empty. */
  memberSince: string;
}

export interface ProfileMembershipLoad {
  /** Still asking: the profile holds its skeleton until this is answered, so nothing moves when it lands. */
  pending: boolean;
  /**
   * Undefined outside a community (`communityId` null) and when they aren't a member or it can't be read, including
   * after a kick or ban turns a loaded entry into a 404 (the last answer is not kept).
   */
  membership?: ProfileMembership;
}

/** What a community knows of a person, for their profile: their roles and when they joined. */
export function useProfileMembership(communityId: string | null, userId: string, enabled = true): ProfileMembershipLoad {
  const asks = enabled && communityId !== null && communityId !== '' && userId !== '';
  const query = useQuery({
    ...membershipControllerFindOneOptions({ path: { communityId: communityId ?? '', userId } }),
    enabled: asks,
    retry: false,
  });
  const data = query.isError ? undefined : query.data;
  const pending = asks && query.isPending;
  return useMemo(
    () =>
      data === undefined
        ? { pending }
        : { pending, membership: { roles: profileRoles(data.roles), memberSince: memberSince(data.joinedAt) } },
    [data, pending],
  );
}

/**
 * Pure: `next`, reusing the previous object for every item `same` says is
 * unchanged, so memo'd rows skip re-rendering on an event that touched
 * someone else. Returns the list and the cache for the next call (members
 * that disappeared are evicted).
 */
export function keepIdentity<T extends { id: string }>(
  next: readonly T[],
  previous: ReadonlyMap<string, T>,
  same: (a: T, b: T) => boolean,
): { items: T[]; cache: Map<string, T> } {
  const cache = new Map<string, T>();
  const items = next.map((item) => {
    const prev = previous.get(item.id);
    const kept = prev && same(prev, item) ? prev : item;
    cache.set(item.id, kept);
    return kept;
  });
  return { items, cache };
}

/** `keepIdentity` across renders. */
export function useIdentityCache<T extends { id: string }>(
  next: readonly T[],
  same: (a: T, b: T) => boolean,
): T[] {
  const cacheRef = useRef<Map<string, T>>(new Map());
  return useMemo(() => {
    const { items, cache } = keepIdentity(next, cacheRef.current, same);
    cacheRef.current = cache;
    return items;
    // `same` is a module-level comparator at every call site
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [next]);
}

/** Every visible online user (`presenceControllerGetBulkPresence`), live via the presence handlers. */
export function useBulkPresence(enabled = true) {
  return useQuery({
    ...presenceControllerGetBulkPresenceOptions(),
    enabled,
    staleTime: 60_000,
  });
}

/**
 * Who of ONE community is online (`presenceControllerGetCommunityPresence`):
 * the community-wide count without downloading the instance's presence. Live
 * via the presence handlers (they invalidate it), refetched on reconnect.
 *
 * A 404 means a backend older than the endpoint: the query errors and callers
 * fall back to what the loaded member pages say.
 */
export function useCommunityPresence(communityId: string | undefined, enabled = true) {
  return useQuery({
    ...presenceControllerGetCommunityPresenceOptions({ path: { communityId: communityId ?? '' } }),
    enabled: enabled && !!communityId,
    staleTime: 60_000,
    // A 404 is an older backend without the endpoint: retrying it only delays
    // the fallback to the loaded pages. Retry once for what a retry can fix
    // (a network error, or a 5xx), and never for another 4xx.
    retry: (failureCount, error) => {
      if (failureCount >= 1) return false;
      const status = getHttpStatus(error);
      return status === undefined || status >= 500;
    },
  });
}

export interface CommunityMemberPages {
  /** Every loaded membership, in server order (undefined until the first page). */
  memberships: MembershipResponseDto[] | undefined;
  isLoading: boolean;
  error: unknown;
  status: QueryStatus;
  hasMore: boolean;
  loadingMore: boolean;
  loadMore(): void;
  refetch(): void;
  /** The membership pages query itself, for a load face that keeps loaded rows through a failed refetch. */
  query: UseQueryResult<unknown>;
}

/**
 * Where a channel's member list comes from. `community`: everyone sees it. `viewers`: the server says it is
 * restricted (private, or a role is denied View), so ask who sees it. `rows`: an older server, which doesn't say:
 * a private channel's member list, as before. `pending`: not known yet, so list nobody (the community's roster must
 * not show, not even for a moment, as the members of a restricted channel).
 */
export type MemberSource = 'pending' | 'community' | 'viewers' | 'rows';

export function memberSource(
  channel: { isPrivate: boolean } | null,
  restricted: boolean | undefined,
  capabilitiesLoading: boolean,
): MemberSource {
  if (channel === null) return 'pending';
  if (restricted === true) return 'viewers';
  // A cached "not restricted" from before the channel was made private still asks the server
  if (restricted === false) return channel.isPrivate ? 'viewers' : 'community';
  if (capabilitiesLoading) return 'pending';
  return channel.isPrivate ? 'rows' : 'community';
}

/** The paginated membership list ("Show more" loads the next 100). */
export function useCommunityMemberPages(communityId: string | undefined, enabled = true): CommunityMemberPages {
  return useMemberPages(
    communityMembersQueryKey(communityId || ''),
    (continuationToken, signal) =>
      membershipControllerFindAllForCommunity({
        path: { communityId: communityId! },
        query: { limit: MEMBER_LIST_PAGE_SIZE, continuationToken },
        throwOnError: true,
        signal,
      }),
    enabled && !!communityId,
  );
}

/** The people who see a restricted channel, paged the same way. */
export function useChannelViewerPages(channelId: string | null, enabled = true): CommunityMemberPages {
  return useMemberPages(
    channelViewersQueryKey(channelId ?? ''),
    (continuationToken, signal) =>
      membershipControllerFindViewersForChannel({
        path: { channelId: channelId! },
        query: { limit: MEMBER_LIST_PAGE_SIZE, continuationToken },
        throwOnError: true,
        signal,
      }),
    enabled && !!channelId,
  );
}

function useMemberPages(
  queryKey: readonly unknown[],
  fetchPage: (continuationToken: string, signal: AbortSignal) => Promise<{ data: PaginatedMembershipsResponseDto }>,
  enabled: boolean,
): CommunityMemberPages {
  const query = useInfiniteQuery({
    queryKey,
    queryFn: async ({ pageParam, signal }) => (await fetchPage(pageParam, signal)).data,
    initialPageParam: '',
    getNextPageParam: (lastPage) => lastPage.continuationToken || undefined,
    // No `maxPages` on purpose: it's a sliding-window CACHE bound in TanStack
    // v5 (fetching page N+1 evicts page 1), which would silently drop
    // already-rendered members past the window. Memory is bounded instead by
    // the 100/page size and user-driven "Show more" pacing.
    enabled,
  });
  const { data, isLoading, error, status, refetch, fetchNextPage, hasNextPage, isFetchingNextPage } = query;

  const memberships = useMemo(
    () =>
      data?.pages.flatMap((page) => {
        // Version-skew tolerance: pre-0.4.0 backends return a plain membership
        // array instead of the { members, continuationToken } envelope. Treat
        // it as one full page, and any other shape as an empty page rather
        // than letting `undefined` entries crash the screen.
        if (Array.isArray(page)) return page as MembershipResponseDto[];
        return page?.members ?? [];
      }),
    [data],
  );

  const loadMore = useCallback(() => {
    if (!isFetchingNextPage && hasNextPage) void fetchNextPage();
  }, [isFetchingNextPage, hasNextPage, fetchNextPage]);

  const refetchPages = useCallback(() => void refetch(), [refetch]);

  return {
    memberships,
    isLoading,
    error,
    status,
    hasMore: !!hasNextPage,
    loadingMore: isFetchingNextPage,
    loadMore,
    refetch: refetchPages,
    query: query as UseQueryResult<unknown>,
  };
}

export interface MemberSummary {
  id: string;
  name: string;
  avatarFileId: string | null;
  /** The display role's name; null for plain members. */
  role: string | null;
  /** Online, away (online and idle), or offline. */
  presence: UserPresence;
  statusText: string | null;
  lastSeen: string | null;
  /** The name of this community's voice room the member is in, if any. */
  inRoom: string | null;
}

/**
 * The community's members **of the loaded pages** (the first 100 until
 * `loadMore`): complete only when `allLoaded`. `aroundCount` is the whole
 * community's online count from the community presence endpoint, so it is
 * known before every page is loaded; when that request fails (or the backend
 * predates the endpoint, a 404) it falls back to the online members among the
 * loaded pages and is null until `allLoaded` — then show `loadedAroundCount`
 * as "N+" next to "Show more".
 */
export interface CommunityMembers {
  /**
   * The island's groups, Discord's way, empty ones left out: one per role that shows (the online members
   * whose highest such role it is, in the roles' order), then Online (no role), then Offline (everyone offline).
   */
  groups: MemberGroup[];
  /** Online members among the loaded pages (the role groups and Online together). */
  loadedAroundCount: number;
  /** Online members in the whole community ("9 online"): from the presence endpoint, else null until every page is loaded. */
  aroundCount: number | null;
  allLoaded: boolean;
  loadMore(): void;
  loadingMore: boolean;
  status: QueryStatus;
  refetch(): void;
  /** The membership pages query (`useQueryLoadState`): loaded rows stay through a failed refetch. */
  pagesQuery: UseQueryResult<unknown>;
}

/** One group of the members island. */
export interface MemberGroup {
  /** `role:<id>`, `online` or `offline`: stable, for React keys and tests. */
  key: string;
  /** The role's name as written, "Online" or "Offline". The island adds the count. */
  title: string;
  members: MemberSummary[];
}

/** What `summarizeMembers` says about a member's display role (null for a plain member). */
export interface MemberEntry {
  summary: MemberSummary;
  rolePosition: number | null;
  roleId: string | null;
}

const sameSummary = (a: MemberSummary, b: MemberSummary) =>
  a.name === b.name &&
  a.avatarFileId === b.avatarFileId &&
  a.role === b.role &&
  a.presence === b.presence &&
  a.statusText === b.statusText &&
  a.lastSeen === b.lastSeen &&
  a.inRoom === b.inRoom;

/** Pure: memberships, presence and room occupancy as member summaries, plus their role positions. */
export function summarizeMembers(
  memberships: readonly MembershipResponseDto[],
  online: Readonly<Record<string, boolean>> | undefined,
  roomOf: ReadonlyMap<string, string>,
  idleUserIds?: readonly string[],
): MemberEntry[] {
  return memberships
    .filter((m) => m.user)
    .map((m) => {
      const user = m.user!;
      const role = computeDisplayRole(m.roles);
      return {
        summary: {
          id: user.id,
          name: user.displayName || user.username,
          avatarFileId: user.avatarUrl ?? null,
          role: role?.name ?? null,
          presence: presenceOf(online?.[user.id] === true, idleUserIds?.includes(user.id) === true),
          statusText: user.status ?? null,
          lastSeen: user.lastSeen ?? null,
          inRoom: roomOf.get(user.id) ?? null,
        },
        rolePosition: role?.position ?? null,
        roleId: role?.id ?? null,
      };
    });
}

/** Member names in the order both shells list them (`localeCompare`, the classic member list's rule). */
export function compareMemberNames(a: string, b: string): number {
  return a.localeCompare(b);
}

/** Within one role: online first, then by name (the classic member list's rule). */
export function compareOnlineThenName(
  a: { online: boolean; name: string },
  b: { online: boolean; name: string },
): number {
  if (a.online !== b.online) return a.online ? -1 : 1;
  return compareMemberNames(a.name, b.name);
}

/**
 * Pure: the island's groups, Discord's way. One group per display role, titled as the role is named, in the roles'
 * order (position, then name), holding the **online** members whose display role it is; "Online" for the online
 * members without a role; "Offline" for every offline member, role or not. Each group by name, case-insensitively
 * (`compareMemberNames`); empty groups are left out.
 */
export function groupMembers(entries: readonly MemberEntry[]): { groups: MemberGroup[]; loadedAroundCount: number } {
  const byName = (a: MemberSummary, b: MemberSummary) => compareMemberNames(a.name, b.name);
  const roles = new Map<string, { title: string; position: number; members: MemberSummary[] }>();
  const online: MemberSummary[] = [];
  const offline: MemberSummary[] = [];
  for (const { summary, rolePosition, roleId } of entries) {
    if (summary.presence === 'offline') offline.push(summary);
    else if (roleId === null || rolePosition === null || summary.role === null) online.push(summary);
    else {
      const group = roles.get(roleId) ?? { title: summary.role, position: rolePosition, members: [] };
      group.members.push(summary);
      roles.set(roleId, group);
    }
  }
  const groups: MemberGroup[] = [...roles.entries()]
    .sort(([, a], [, b]) => a.position - b.position || compareMemberNames(a.title, b.title))
    .map(([id, group]) => ({ key: `role:${id}`, title: group.title, members: group.members.sort(byName) }));
  groups.push({ key: 'online', title: 'Online', members: online.sort(byName) });
  groups.push({ key: 'offline', title: 'Offline', members: offline.sort(byName) });
  return {
    groups: groups.filter((group) => group.members.length > 0),
    loadedAroundCount: entries.length - offline.length,
  };
}

/**
 * The community's members for the members island (role groups, Online, Offline). With `viewersOf`, only those who
 * see that channel.
 */
export function useCommunityMembers(communityId: string, enabled = true, viewersOf: string | null = null): CommunityMembers {
  const everyone = useCommunityMemberPages(communityId, enabled && viewersOf === null);
  const viewers = useChannelViewerPages(viewersOf, enabled);
  const pages = viewersOf === null ? everyone : viewers;
  const hasLoadedMembers = (pages.memberships?.length ?? 0) > 0;
  const presence = useBulkPresence(hasLoadedMembers);
  // The community-wide count, without the pages having to reach the last one.
  const communityPresence = useCommunityPresence(communityId, hasLoadedMembers && viewersOf === null);
  const { voice } = useCommunityChannels(communityId);
  const { state: voiceState } = useVoiceConnection();
  // Your own room: no 120 s poll (LiveKit is the live source there, see
  // useVoiceRoomPeople); its presence entry still loads once and the voice
  // socket handlers keep it patched.
  const ownRoomId = voiceState.isConnected ? voiceState.currentChannelId : null;

  // Who is in which of this community's rooms (the same presence queries the
  // left island's voice cards read, so no extra requests).
  const rooms = useQueries({
    queries: voice.map((room) => ({
      ...voicePresenceControllerGetChannelPresenceOptions({ path: { channelId: room.id } }),
      refetchInterval: room.id === ownRoomId ? (false as const) : 120_000,
      enabled,
    })),
  });
  const roomData = rooms.map((r) => r.data);
  const roomKey = roomData.map((d) => d?.users.map((u) => u.id).join(',') ?? '').join('|');
  const roomOf = useMemo(() => {
    const map = new Map<string, string>();
    voice.forEach((room, i) => {
      for (const user of roomData[i]?.users ?? []) map.set(user.id, room.name);
    });
    return map;
    // roomKey captures roomData's content; roomData itself is a fresh array every render
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [voice, roomKey]);

  const summaries = useMemo(
    () => summarizeMembers(pages.memberships ?? [], presence.data?.presence, roomOf, presence.data?.idleUserIds),
    [pages.memberships, presence.data, roomOf],
  );
  const kept = useIdentityCache(
    useMemo(() => summaries.map((s) => s.summary), [summaries]),
    sameSummary,
  );
  const grouped = useMemo(
    () => groupMembers(summaries.map((s, i) => ({ ...s, summary: kept[i] }))),
    [summaries, kept],
  );

  const status: QueryStatus =
    pages.status === 'error' || presence.status === 'error'
      ? 'error'
      : pages.status === 'pending' || (presence.status === 'pending' && presence.fetchStatus !== 'idle')
        ? 'pending'
        : 'success';
  const { refetch: refetchPresence, error: presenceError } = presence;
  const { error: pagesError, refetch: refetchPages } = pages;
  const refetch = useCallback(() => {
    if (pagesError) refetchPages();
    if (presenceError) void refetchPresence();
  }, [pagesError, refetchPages, presenceError, refetchPresence]);
  const allLoaded = pages.status === 'success' && !pages.hasMore;

  return {
    ...grouped,
    // The endpoint's count when it answers; otherwise the old page-based one
    // (a backend without the endpoint answers 404, an error leaves it null).
    aroundCount:
      (viewersOf === null ? communityPresence.data?.onlineCount : undefined) ?? (allLoaded ? grouped.loadedAroundCount : null),
    allLoaded,
    loadMore: pages.loadMore,
    loadingMore: pages.loadingMore,
    status,
    refetch,
    pagesQuery: pages.query,
  };
}

/** A channel as the members model needs it. */
export interface MembersChannel {
  id: string;
  isPrivate: boolean;
}

const NO_ROOMS: ReadonlyMap<string, string> = new Map();
const noop = () => undefined;

/**
 * The members of a channel (design F4, #1349). Who is listed follows `memberSource`: the community's members for a
 * channel everyone sees; the people who see it, with their roles, for a restricted one; and, from an older server, a
 * private channel's member list (no display roles, so no role groups). While that is not known nothing is fetched and
 * nothing is listed.
 */
export function useChannelMembers(communityId: string, channel: MembersChannel | null): CommunityMembers {
  const { caps, isLoading } = useChannelPermissions(communityId, channel?.id);
  const source = memberSource(channel, caps?.restricted, isLoading);
  const paged = source === 'community' || source === 'viewers';
  const isPrivate = source === 'rows';
  const community = useCommunityMembers(communityId, paged, source === 'viewers' ? (channel?.id ?? null) : null);
  const query = useQuery({
    ...channelMembershipControllerFindAllForChannelOptions({ path: { channelId: channel?.id ?? '' } }),
    enabled: isPrivate,
  });
  const memberships = isPrivate ? query.data : undefined;
  const presence = useBulkPresence(isPrivate && (memberships?.length ?? 0) > 0);
  const summaries = useMemo(
    () =>
      summarizeMembers(
        (memberships ?? []).map((m) => ({ user: m.user, roles: [] }) as unknown as MembershipResponseDto),
        presence.data?.presence,
        NO_ROOMS,
        presence.data?.idleUserIds,
      ),
    [memberships, presence.data],
  );
  const kept = useIdentityCache(
    useMemo(() => summaries.map((s) => s.summary), [summaries]),
    sameSummary,
  );
  const grouped = useMemo(
    () => groupMembers(summaries.map((s, i) => ({ ...s, summary: kept[i] }))),
    [summaries, kept],
  );
  const { refetch: refetchMembers } = query;
  const refetch = useCallback(() => void refetchMembers(), [refetchMembers]);
  if (paged) return community;
  const status: QueryStatus =
    !isPrivate ? 'pending' : query.status === 'error' ? 'error' : query.status === 'pending' ? 'pending' : 'success';
  return {
    ...grouped,
    // One request lists every member of a private channel, so the loaded count is the whole count.
    aroundCount: isPrivate && query.status === 'success' ? grouped.loadedAroundCount : null,
    allLoaded: isPrivate && query.status === 'success',
    loadMore: noop,
    loadingMore: false,
    status,
    refetch,
    pagesQuery: query as UseQueryResult<unknown>,
  };
}
