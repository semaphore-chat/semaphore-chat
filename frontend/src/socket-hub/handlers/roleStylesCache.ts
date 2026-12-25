/**
 * The role styles and online members caches (#1285) as socket events keep them: patched where the event says
 * enough, else refetched. A community where many people change at once must not be asked by every client at once,
 * so the online members are refetched at most once per 10 s, after a random delay of up to 5 s.
 */
import type { QueryClient } from '@tanstack/react-query';
import {
  presenceControllerGetCommunityPresenceQueryKey,
  userControllerGetProfileQueryKey,
} from '../../api-client/@tanstack/react-query.gen';
import type { CommunityRoleStylesDto, OnlineMembersDto, PaginatedMembershipsResponseDto } from '../../api-client/types.gen';
import { communityMembersQueryKey } from '../../utils/membershipQueryKeys';
import { byOperation } from '../../utils/operationKey';

export const ONLINE_REFETCH_INTERVAL_MS = 10_000;
export const ONLINE_REFETCH_JITTER_MS = 5_000;

const STYLES_KEY = 'rolesControllerGetRoleStyles';
const ONLINE_KEY = 'membershipControllerFindOnline';

const stylesFilter = (communityId?: string) => ({
  queryKey: byOperation(STYLES_KEY, communityId ? { path: { communityId } } : {}),
});
const onlineFilter = (communityId?: string) => ({
  queryKey: byOperation(ONLINE_KEY, communityId ? { path: { communityId } } : {}),
});

export function invalidateRoleStyles(queryClient: QueryClient): void {
  restartFirstLoad(queryClient, stylesFilter());
  void queryClient.invalidateQueries(stylesFilter());
}

/**
 * Invalidating joins a first load already on its way (there is no data to keep) and its answer, maybe older than the
 * event, marks the query fresh: cancel it, so the invalidation that follows asks again.
 */
function restartFirstLoad(queryClient: QueryClient, filter: ReturnType<typeof stylesFilter>): void {
  void queryClient.cancelQueries({ ...filter, predicate: (query) => query.state.data === undefined });
}

/**
 * Patch every cached answer that the patch changes. `setQueryData` counts as a fresh answer, and a cache that is off
 * screen would lose its pending invalidation (and look newer than it is): keep both.
 */
function patchCached<T>(queryClient: QueryClient, filter: ReturnType<typeof stylesFilter>, patch: (data: T) => T): void {
  for (const query of queryClient.getQueryCache().findAll(filter)) {
    const { data, dataUpdatedAt, isInvalidated } = query.state;
    if (data === undefined) continue;
    const next = patch(data as T);
    if (next === data) continue;
    queryClient.setQueryData(query.queryKey, next, { updatedAt: dataUpdatedAt });
    if (isInvalidated) query.invalidate();
  }
}

/**
 * The reader was given or lost a role, or (re)joined: what they may read changed, so both are asked again. A cache
 * with no answer (a refusal among them) is reset: invalidated only, it would not be asked on its next mount.
 */
export function refreshForReader(queryClient: QueryClient, communityId: string, userId: string): void {
  const me = queryClient.getQueryData<{ id: string }>(userControllerGetProfileQueryKey());
  // Not known yet who this is: refetch rather than miss it
  if (me && me.id !== userId) return;
  for (const filter of [stylesFilter(communityId), onlineFilter(communityId)]) {
    void queryClient.resetQueries({ ...filter, predicate: (query) => query.state.data === undefined });
    void queryClient.invalidateQueries({ ...filter, predicate: (query) => query.state.data !== undefined });
  }
}

function patchStyles(
  queryClient: QueryClient,
  communityId: string,
  patch: (data: CommunityRoleStylesDto) => CommunityRoleStylesDto,
): void {
  patchCached<CommunityRoleStylesDto>(queryClient, stylesFilter(communityId), (old) => (Array.isArray(old?.roles) ? patch(old) : old));
  // An answer on its way may predate this event: ask again.
  if (queryClient.isFetching(stylesFilter(communityId)) > 0) {
    restartFirstLoad(queryClient, stylesFilter(communityId));
    void queryClient.invalidateQueries(stylesFilter(communityId));
  }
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
  patchCached<OnlineMembersDto>(queryClient, onlineFilter(communityId), (old) => (Array.isArray(old?.members) ? patch(old) : old));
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

/** Someone came online: a known person's idle flag is patched; a member a cached list lacks is fetched. */
export function patchOnlinePresence(queryClient: QueryClient, userId: string, idle: boolean): void {
  patchOnline(queryClient, undefined, (data) => {
    const member = data.members.find((m) => m.userId === userId);
    if (!member || member.idle === idle) return data;
    return { ...data, members: data.members.map((m) => (m === member ? { ...m, idle } : m)) };
  });
  if (listsMissing(queryClient, userId).length === 0) return;
  candidates.add(userId);
  startTimer(queryClient);
}

/** The communities whose cached online list could gain this person: not listed there, and not a cut list. */
function listsMissing(queryClient: QueryClient, userId: string): string[] {
  return queryClient
    .getQueryCache()
    .findAll(onlineFilter())
    .flatMap((query) => {
      const data = query.state.data as OnlineMembersDto | undefined;
      if (!Array.isArray(data?.members) || data.truncated || data.members.some((m) => m.userId === userId)) return [];
      return [(query.queryKey[0] as { path: { communityId: string } }).path.communityId];
    });
}

const presenceKey = (communityId: string) => presenceControllerGetCommunityPresenceQueryKey({ path: { communityId } });

/** Whether the caches say this person is of this community (presence events also come from DMs and friends). */
function isOfCommunity(queryClient: QueryClient, communityId: string, userId: string): boolean {
  const presence = queryClient.getQueryData<{ onlineUserIds?: string[] }>(presenceKey(communityId));
  if (presence?.onlineUserIds?.includes(userId)) return true;
  const loaded = queryClient.getQueryData<{ pages?: PaginatedMembershipsResponseDto[] }>(communityMembersQueryKey(communityId));
  return !!loaded?.pages?.some((page) => page?.members?.some((m) => m.user?.id === userId));
}

/** Whether one of the people seen coming online belongs in a list that lacks them. */
async function anyCandidateBelongs(queryClient: QueryClient, userIds: readonly string[]): Promise<boolean> {
  const missing = () => userIds.flatMap((userId) => listsMissing(queryClient, userId).map((communityId) => ({ communityId, userId })));
  const belongs = () => missing().some(({ communityId, userId }) => isOfCommunity(queryClient, communityId, userId));
  if (belongs()) return true;
  // Someone who has only just come online may be in no cached answer yet: ask who of the community is online.
  await Promise.all(
    [...new Set(missing().map((m) => m.communityId))].map((communityId) =>
      queryClient.refetchQueries({ queryKey: presenceKey(communityId), type: 'active' }, { cancelRefetch: false }),
    ),
  );
  return belongs();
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
/** An event that says enough by itself asked for the next refetch. */
let wanted = false;
/** People seen coming online whom a list lacks: a reason to refetch only if they are of that community. */
const candidates = new Set<string>();

/** Tests only. */
export function resetOnlineRefetch(): void {
  if (timer !== null) clearTimeout(timer);
  timer = null;
  lastRefetchAt = -Infinity;
  wanted = false;
  candidates.clear();
}

export function scheduleOnlineRefetch(queryClient: QueryClient): void {
  if (queryClient.getQueryCache().findAll(onlineFilter()).length === 0) return;
  wanted = true;
  startTimer(queryClient);
}

function startTimer(queryClient: QueryClient): void {
  if (timer !== null) return;
  const wait = Math.max(0, lastRefetchAt + ONLINE_REFETCH_INTERVAL_MS - Date.now());
  timer = setTimeout(
    async () => {
      timer = null;
      lastRefetchAt = Date.now();
      const forced = wanted;
      const seen = [...candidates];
      wanted = false;
      candidates.clear();
      if (forced || (await anyCandidateBelongs(queryClient, seen))) void queryClient.invalidateQueries(onlineFilter());
    },
    wait + Math.random() * ONLINE_REFETCH_JITTER_MS,
  );
}
