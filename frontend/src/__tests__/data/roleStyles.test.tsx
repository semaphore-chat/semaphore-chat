import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { renderHook, waitFor, act } from '@testing-library/react';
import { QueryObserver } from '@tanstack/react-query';
import { QueryClient } from '@tanstack/react-query';
import { http, HttpResponse } from 'msw';
import { server } from '../msw/server';
import { createTestQueryClient, createTestWrapper } from '../test-utils';

vi.mock('../../api-client/client.gen', async (importOriginal) => {
  const { createClient, createConfig } = await import('../../api-client/client');
  return {
    ...(await importOriginal<Record<string, unknown>>()),
    client: createClient(createConfig({ baseUrl: 'http://localhost:3000' })),
  };
});

import { indexRoleStyles, useAuthorColour, useRoleStyles } from '../../data/roleStyles';
import { joinOnlineMembers, computeDisplayRole, computeColourRole } from '../../data/members';
import {
  dropMember,
  invalidateRoleStyles,
  patchOnlineOffline,
  patchOnlinePresence,
  resetOnlineRefetch,
  scheduleOnlineRefetch,
  setRoleHolder,
} from '../../socket-hub/handlers/roleStylesCache';
import {
  membershipControllerFindOnlineQueryKey,
  presenceControllerGetCommunityPresenceQueryKey,
  rolesControllerGetRoleStylesQueryKey,
} from '../../api-client/@tanstack/react-query.gen';
import { communityMembersQueryKey } from '../../utils/membershipQueryKeys';
import type { OnlineMembersDto, RoleStyleDto } from '../../api-client/types.gen';

const BASE = 'http://localhost:3000';
const style = (id: string, position: number, extra: Partial<RoleStyleDto>): RoleStyleDto => ({
  id,
  name: id,
  position,
  colour: null,
  hoist: false,
  userIds: [],
  ...extra,
});
/** Highest rank first, as the server sends them. */
const STYLES = {
  roles: [
    style('hoist-only', 1, { hoist: true, userIds: ['u1'] }),
    style('red', 2, { colour: '#ff0000', userIds: ['u1', 'u2'] }),
    style('tie-a', 3, { colour: '#00ff00', hoist: true, userIds: ['u2', 'u3'] }),
    style('tie-b', 3, { colour: '#0000ff', hoist: true, userIds: ['u3'] }),
  ],
};
const stylesKey = rolesControllerGetRoleStylesQueryKey({ path: { communityId: 'c-1' } });
const onlineKey = membershipControllerFindOnlineQueryKey({ path: { communityId: 'c-1' } });
const online = (...ids: string[]) =>
  ({
    total: ids.length,
    truncated: false,
    members: ids.map((userId) => ({ userId, idle: false, joinedAt: '', user: { id: userId } })),
  }) as unknown as OnlineMembersDto;

describe('indexRoleStyles', () => {
  it('colour and group each come from the highest role that has one; a tie goes to the first', () => {
    const styles = indexRoleStyles(STYLES);
    expect([styles.colourOf('u1'), styles.groupOf('u1')?.id]).toEqual(['#ff0000', 'hoist-only']);
    expect([styles.colourOf('u2'), styles.groupOf('u2')?.id]).toEqual(['#ff0000', 'tie-a']);
    expect(styles.colourOf('u3')).toBe('#00ff00');
    expect([styles.colourOf('nobody'), styles.groupOf('nobody')]).toEqual([null, null]);
    expect(indexRoleStyles(STYLES)).toBe(styles);
  });

  it('an answer that is not styles (an HTML page with a 200) is no styles', () => {
    expect(indexRoleStyles('<!doctype html>' as never).colourOf('u1')).toBeNull();
  });

  it('without the fields of a newer server every role groups and none colours', () => {
    const role = { id: 'r', name: 'r', position: 1, isDefault: false } as never;
    expect(computeDisplayRole([role])?.id).toBe('r');
    expect(computeColourRole([role])).toBeUndefined();
  });
});

describe('useRoleStyles / useAuthorColour', () => {
  it('a row renders again only when its own person’s colour changes', async () => {
    server.use(http.get(`${BASE}/api/roles/community/c-1/styles`, () => HttpResponse.json(STYLES)));
    const queryClient = createTestQueryClient();
    let renders = 0;
    const { result } = renderHook(
      () => {
        renders += 1;
        return useAuthorColour('c-1', 'u1');
      },
      { wrapper: createTestWrapper({ queryClient }) },
    );
    await waitFor(() => expect(result.current).toBe('#ff0000'));
    const before = renders;
    act(() => setRoleHolder(queryClient, { communityId: 'c-1', roleId: 'tie-b', userId: 'u9' }, true));
    expect(renders).toBe(before);
    act(() => setRoleHolder(queryClient, { communityId: 'c-1', roleId: 'red', userId: 'u1' }, false));
    await waitFor(() => expect(result.current).toBeNull());
  });

  it.each([404, 403])('a %i gives no styles and is asked once', async (status) => {
    let asked = 0;
    server.use(
      http.get(`${BASE}/api/roles/community/c-1/styles`, () => {
        asked += 1;
        return HttpResponse.json({ statusCode: status }, { status });
      }),
    );
    const queryClient = createTestQueryClient();
    const wrapper = createTestWrapper({ queryClient });
    const first = renderHook(() => useRoleStyles('c-1'), { wrapper });
    await waitFor(() => expect(queryClient.getQueryState(stylesKey)?.status).toBe('error'));
    expect(first.result.current.styles).toBeUndefined();
    first.unmount();
    renderHook(() => useRoleStyles('c-1'), { wrapper });
    await act(() => Promise.resolve());
    expect(asked).toBe(1);
  });

  it.each([500, 429])('after a passing %i, opening the list again asks again', async (status) => {
    let failing = true;
    server.use(
      http.get(`${BASE}/api/roles/community/c-1/styles`, () => {
        return failing ? HttpResponse.json({ statusCode: status }, { status }) : HttpResponse.json(STYLES);
      }),
    );
    const queryClient = createTestQueryClient();
    const wrapper = createTestWrapper({ queryClient });
    const first = renderHook(() => useRoleStyles('c-1'), { wrapper });
    await waitFor(() => expect(queryClient.getQueryState(stylesKey)?.status).toBe('error'), { timeout: 4000 });
    first.unmount();
    failing = false;
    const second = renderHook(() => useRoleStyles('c-1'), { wrapper });
    await waitFor(() => expect(second.result.current.styles?.colourOf('u1')).toBe('#ff0000'));
  });

  it('a role event during the very first load asks again', async () => {
    let asked = 0;
    let release!: () => void;
    const held = new Promise<void>((resolve) => (release = resolve));
    server.use(
      http.get(`${BASE}/api/roles/community/c-1/styles`, async () => {
        asked += 1;
        if (asked > 1) return HttpResponse.json(STYLES);
        await held;
        return HttpResponse.json({ roles: [] });
      }),
    );
    const queryClient = createTestQueryClient();
    const { result } = renderHook(() => useRoleStyles('c-1'), { wrapper: createTestWrapper({ queryClient }) });
    await waitFor(() => expect(asked).toBe(1));
    act(() => invalidateRoleStyles(queryClient));
    release();
    await waitFor(() => expect(result.current.styles?.colourOf('u1')).toBe('#ff0000'));
    expect(asked).toBe(2);
  });

  it('an online answer that is not a list (an HTML page with a 200) lists the pages alone', async () => {
    const paged = [{ user: { id: 'u1' }, roles: [] }] as never;
    expect(joinOnlineMembers(paged, '<!doctype html>' as never, { u1: true }, []).memberships).toBe(paged);
  });

  it('asks nothing outside a community', async () => {
    const queryClient = createTestQueryClient();
    const { result } = renderHook(() => useAuthorColour('', 'u1'), { wrapper: createTestWrapper({ queryClient }) });
    expect(result.current).toBeNull();
    expect(queryClient.isFetching()).toBe(0);
  });
});

describe('role styles and online caches', () => {
  let queryClient: QueryClient;
  beforeEach(() => {
    vi.useFakeTimers();
    resetOnlineRefetch();
    queryClient = new QueryClient();
    queryClient.setQueryData(stylesKey, STYLES);
    queryClient.setQueryData(onlineKey, online('u1', 'u2'));
  });
  afterEach(() => vi.useRealTimers());

  const holders = () => queryClient.getQueryData<typeof STYLES>(stylesKey)!.roles.map((r) => r.userIds);
  const list = () => queryClient.getQueryData<OnlineMembersDto>(onlineKey)!;

  it.each([
    ['styles', stylesKey],
    ['online', onlineKey],
  ])('a stale %s cache that is not on screen stays stale, and keeps its age, through events', async (_name, key) => {
    vi.setSystemTime(1_000);
    queryClient.setQueryData(key, key === stylesKey ? STYLES : online('u1', 'u2'));
    await queryClient.invalidateQueries({ queryKey: key });
    vi.setSystemTime(60_000);
    const stale = () => [queryClient.getQueryState(key)!.isInvalidated, queryClient.getQueryState(key)!.dataUpdatedAt];
    // Nothing to change in it
    setRoleHolder(queryClient, { communityId: 'c-1', roleId: 'plain', userId: 'u5' }, true);
    patchOnlineOffline(queryClient, 'nobody');
    expect(stale()).toEqual([true, 1_000]);
    // Something to change in it
    dropMember(queryClient, 'c-1', 'u1');
    expect(stale()).toEqual([true, 1_000]);
  });

  it('assign and unassign patch the holders; an unlisted role changes nothing', () => {
    const before = queryClient.getQueryData(stylesKey);
    setRoleHolder(queryClient, { communityId: 'c-1', roleId: 'plain', userId: 'u5' }, true);
    expect(queryClient.getQueryData(stylesKey)).toBe(before);
    setRoleHolder(queryClient, { communityId: 'c-1', roleId: 'red', userId: 'u5' }, true);
    expect(holders()[1]).toEqual(['u1', 'u2', 'u5']);
  });

  it('a leaver loses styles and the online entry', () => {
    dropMember(queryClient, 'c-1', 'u1');
    expect(holders().flat()).not.toContain('u1');
    expect(list().members.map((m) => m.userId)).toEqual(['u2']);
    expect(list().total).toBe(1);
  });

  it('offline moves a known person at once; known idle is patched without a fetch', () => {
    const spy = vi.spyOn(queryClient, 'invalidateQueries');
    patchOnlinePresence(queryClient, 'u1', true);
    expect(list().members[0].idle).toBe(true);
    patchOnlineOffline(queryClient, 'u2');
    expect(list().members.map((m) => m.userId)).toEqual(['u1']);
    vi.advanceTimersByTime(60_000);
    expect(spy).not.toHaveBeenCalled();
  });

  const presenceKey = presenceControllerGetCommunityPresenceQueryKey({ path: { communityId: 'c-1' } });
  const inCommunity = (...ids: string[]) => queryClient.setQueryData(presenceKey, { onlineUserIds: ids, onlineCount: ids.length, memberCount: 9 });
  const onlineRefetched = () => queryClient.getQueryState(onlineKey)!.isInvalidated;

  it('someone who is not of this community never refetches the list', async () => {
    inCommunity('u1', 'u2');
    patchOnlinePresence(queryClient, 'stranger', false);
    await vi.advanceTimersByTimeAsync(60_000);
    expect(onlineRefetched()).toBe(false);
  });

  it('a loaded member or one in the community ids refetches it', async () => {
    inCommunity('u1', 'u2', 'u7');
    patchOnlinePresence(queryClient, 'u7', false);
    await vi.advanceTimersByTimeAsync(20_000);
    expect(onlineRefetched()).toBe(true);

    queryClient.setQueryData(onlineKey, online('u1'));
    queryClient.setQueryData(communityMembersQueryKey('c-1'), { pages: [{ members: [{ userId: 'u6', user: { id: 'u6' } }] }], pageParams: [''] });
    patchOnlinePresence(queryClient, 'u6', false);
    await vi.advanceTimersByTimeAsync(20_000);
    expect(onlineRefetched()).toBe(true);
  });

  it('the community ids are asked again before someone is called a stranger', async () => {
    let ids = ['u1'];
    const observer = new QueryObserver(queryClient, {
      queryKey: presenceKey,
      queryFn: () => Promise.resolve({ onlineUserIds: ids, onlineCount: ids.length, memberCount: 9 }),
      staleTime: Infinity,
    });
    const stop = observer.subscribe(() => undefined);
    await vi.advanceTimersByTimeAsync(0);
    ids = ['u1', 'u7'];
    patchOnlinePresence(queryClient, 'u7', false);
    await vi.advanceTimersByTimeAsync(20_000);
    expect(onlineRefetched()).toBe(true);
    stop();
  });

  it('a truncated list is not refetched for someone coming online', async () => {
    inCommunity('u1', 'u2', 'u7');
    queryClient.setQueryData(onlineKey, { ...online('u1'), truncated: true });
    patchOnlinePresence(queryClient, 'u7', false);
    await vi.advanceTimersByTimeAsync(20_000);
    expect(onlineRefetched()).toBe(false);
  });

  it('unknown people are fetched at most once per 10 s, after a random delay', async () => {
    inCommunity('u8', 'u9');
    const spy = vi.spyOn(queryClient, 'invalidateQueries');
    const random = vi.spyOn(Math, 'random').mockReturnValue(0.5);
    patchOnlinePresence(queryClient, 'u8', false);
    patchOnlinePresence(queryClient, 'u9', false);
    await vi.advanceTimersByTimeAsync(2_499);
    expect(spy).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(1);
    expect(spy).toHaveBeenCalledTimes(1);
    scheduleOnlineRefetch(queryClient);
    await vi.advanceTimersByTimeAsync(12_499);
    expect(spy).toHaveBeenCalledTimes(1);
    await vi.advanceTimersByTimeAsync(1);
    expect(spy).toHaveBeenCalledTimes(2);
    random.mockRestore();
  });
});

describe('joinOnlineMembers', () => {
  const paged = [{ user: { id: 'u1' }, roles: [] }] as never;

  it('adds late joiners once, and believes a later offline event', () => {
    const all = joinOnlineMembers(paged, online('u1', 'u2', 'u3'), { u3: false }, []);
    expect(all.memberships.map((m) => m.user!.id)).toEqual(['u2', 'u3', 'u1']);
    expect(all.presence).toEqual({ u1: true, u2: true, u3: false });
  });

  it('is the pages alone without the online list', () => {
    expect(joinOnlineMembers(paged, undefined, undefined, undefined).memberships).toBe(paged);
  });
});
