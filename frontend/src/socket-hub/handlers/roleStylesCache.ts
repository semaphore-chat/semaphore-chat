/**
 * The role styles and online members caches (#1285) as socket events keep them: patched where the event says
 * enough, else refetched. A community where many people change at once must not be asked by every client at once,
 * so the online members are refetched at most once per 10 s, after a random delay of up to 5 s.
 */
import type { QueryClient } from '@tanstack/react-query';
import type { CommunityRoleStylesDto, OnlineMembersDto } from '../../api-client/types.gen';

export const ONLINE_REFETCH_INTERVAL_MS = 10_000;
export const ONLINE_REFETCH_JITTER_MS = 5_000;

const STYLES_KEY = 'rolesControllerGetRoleStyles';
const ONLINE_KEY = 'membershipControllerFindOnline';

const stylesFilter = (communityId?: string) => ({
  queryKey: [{ _id: STYLES_KEY, ...(communityId ? { path: { communityId } } : {}) }],
});
const onlineFilter = (communityId?: string) => ({
  queryKey: [{ _id: ONLINE_KEY, ...(communityId ? { path: { communityId } } : {}) }],
});

export function invalidateRoleStyles(queryClient: QueryClient): void {
  void queryClient.invalidateQueries(stylesFilter());
}

function patchStyles(
  queryClient: QueryClient,
  communityId: string,
  patch: (data: CommunityRoleStylesDto) => CommunityRoleStylesDto,
): void {
  queryClient.setQueriesData<CommunityRoleStylesDto>(stylesFilter(communityId), (old) => (Array.isArray(old?.roles) ? patch(old) : old));
  // An answer on its way may predate this event: ask again.
  if (queryClient.isFetching(stylesFilter(communityId)) > 0) void queryClient.invalidateQueries(stylesFilter(communityId));
}

/** A role was assigned or unassigned. A role that isn't listed has no style, so there is nothing to change. */
export function setRoleHolder(
  queryClient: QueryClient,
  { communityId, roleId, userId }: { communityId: string; roleId: string; userId: string },
  holds: boolean,
): void {
  patchStyles(queryClient, communityId, (data) => {
    const role = data.roles.find((r) => r.id === roleId);
    if (!role || role.userIds.includes(userId) === holds) return data;
    const userIds = holds ? [...role.userIds, userId] : role.userIds.filter((id) => id !== userId);
    return { ...data, roles: data.roles.map((r) => (r === role ? { ...role, userIds } : r)) };
  });
}

function patchOnline(
  queryClient: QueryClient,
  communityId: string | undefined,
  patch: (data: OnlineMembersDto) => OnlineMembersDto,
): void {
  queryClient.setQueriesData<OnlineMembersDto>(onlineFilter(communityId), (old) => (Array.isArray(old?.members) ? patch(old) : old));
}

function without(data: OnlineMembersDto, userId: string): OnlineMembersDto {
  const members = data.members.filter((m) => m.userId !== userId);
  if (members.length === data.members.length) return data;
  return { ...data, members, total: Math.max(0, data.total - 1) };
}

/** Someone left, was kicked or banned: they lose their styles and leave the online list. */
export function dropMember(queryClient: QueryClient, communityId: string, userId: string): void {
  patchStyles(queryClient, communityId, (data) => {
    if (!data.roles.some((r) => r.userIds.includes(userId))) return data;
    return { ...data, roles: data.roles.map((r) => ({ ...r, userIds: r.userIds.filter((id) => id !== userId) })) };
  });
  patchOnline(queryClient, communityId, (data) => without(data, userId));
  scheduleOnlineRefetch(queryClient);
}

export function patchOnlineOffline(queryClient: QueryClient, userId: string): void {
  patchOnline(queryClient, undefined, (data) => without(data, userId));
}

/** Someone came online: a known person's idle flag is patched; someone unknown to a list on screen is fetched. */
export function patchOnlinePresence(queryClient: QueryClient, userId: string, idle: boolean): void {
  patchOnline(queryClient, undefined, (data) => {
    const member = data.members.find((m) => m.userId === userId);
    if (!member || member.idle === idle) return data;
    return { ...data, members: data.members.map((m) => (m === member ? { ...m, idle } : m)) };
  });
  const unknown = queryClient
    .getQueryCache()
    .findAll(onlineFilter())
    .some((query) => {
      const data = query.state.data as OnlineMembersDto | undefined;
      return Array.isArray(data?.members) && !data.members.some((m) => m.userId === userId);
    });
  if (unknown) scheduleOnlineRefetch(queryClient);
}

/** A role was assigned to someone the online list may not hold yet (a new member gets the default role). */
export function refetchOnlineIfUnknown(queryClient: QueryClient, communityId: string, userId: string): void {
  const unknown = queryClient
    .getQueryCache()
    .findAll(onlineFilter(communityId))
    .some((query) => {
      const data = query.state.data as OnlineMembersDto | undefined;
      return Array.isArray(data?.members) && !data.members.some((m) => m.userId === userId);
    });
  if (unknown) scheduleOnlineRefetch(queryClient);
}

let lastRefetchAt = -Infinity;
let timer: ReturnType<typeof setTimeout> | null = null;

/** Tests only. */
export function resetOnlineRefetch(): void {
  if (timer !== null) clearTimeout(timer);
  timer = null;
  lastRefetchAt = -Infinity;
}

export function scheduleOnlineRefetch(queryClient: QueryClient): void {
  if (timer !== null || queryClient.getQueryCache().findAll(onlineFilter()).length === 0) return;
  const wait = Math.max(0, lastRefetchAt + ONLINE_REFETCH_INTERVAL_MS - Date.now());
  timer = setTimeout(
    () => {
      timer = null;
      lastRefetchAt = Date.now();
      void queryClient.invalidateQueries(onlineFilter());
    },
    wait + Math.random() * ONLINE_REFETCH_JITTER_MS,
  );
}
