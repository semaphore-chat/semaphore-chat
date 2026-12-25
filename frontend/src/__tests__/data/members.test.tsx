import { describe, it, expect, vi, beforeEach } from 'vitest';
import { renderHook, waitFor, act } from '@testing-library/react';
import { http, HttpResponse } from 'msw';
import { server } from '../msw/server';
import { createTestQueryClient, createTestWrapper, createChannel } from '../test-utils';

vi.mock('../../api-client/client.gen', async (importOriginal) => {
  const { createClient, createConfig } = await import('../../api-client/client');
  return {
    ...(await importOriginal<Record<string, unknown>>()),
    client: createClient(createConfig({ baseUrl: 'http://localhost:3000' })),
  };
});

const voice = vi.hoisted(() => ({ state: { isConnected: false, currentChannelId: null as string | null } }));
vi.mock('../../hooks/useVoiceConnection', () => ({ useVoiceConnection: () => ({ state: voice.state, actions: {} }) }));

import { useCommunityMembers, useChannelMembers, computeDisplayRole, profileRoles, memberSince, useProfileMembership, keepIdentity, groupMembers, summarizeMembers, type MemberSummary } from '../../data/members';
import { handleUserOnline, resetCommunityPresenceThrottle } from '../../socket-hub/handlers/presenceHandlers';
import { handleReconnect } from '../../socket-hub/handlers/reconnectHandlers';
import { presenceControllerGetCommunityPresenceQueryKey } from '../../api-client/@tanstack/react-query.gen';

const BASE = 'http://localhost:3000';

const memberRole = { id: 'r-member', name: 'Member', position: 100, isDefault: true };
const admin = { id: 'r-admin', name: 'admin', position: 1, isDefault: false, hoist: true };
const mod = { id: 'r-mod', name: 'mod', position: 5, isDefault: false, hoist: true };

function membership(n: number, roles: unknown[] = [memberRole], extra: Record<string, unknown> = {}) {
  const id = `user-${n}`;
  return {
    id: `m-${n}`,
    userId: id,
    communityId: 'c-1',
    joinedAt: '2026-01-01T00:00:00Z',
    roles,
    user: {
      id,
      username: `user${n}`,
      displayName: `User ${n}`,
      avatarUrl: `file-${n}`,
      status: null,
      lastSeen: '2026-11-15T10:00:00Z',
      ...extra,
    },
  };
}

/** `total` members in pages of 100, with continuation tokens. */
function memberPages(total: number, rolesFor: (n: number) => unknown[] = () => [memberRole]) {
  const all = Array.from({ length: total }, (_, i) => membership(i + 1, rolesFor(i + 1)));
  return http.get(`${BASE}/api/membership/community/c-1`, ({ request }) => {
    const token = new URL(request.url).searchParams.get('continuationToken') || '0';
    const start = Number(token);
    const next = start + 100;
    return HttpResponse.json({
      members: all.slice(start, next),
      continuationToken: next < total ? String(next) : undefined,
    });
  });
}

function bulkPresence(online: Record<string, boolean>, idleUserIds: string[] = []) {
  return http.get(`${BASE}/api/presence/users/bulk`, () =>
    HttpResponse.json(idleUserIds === undefined ? { presence: online } : { presence: online, idleUserIds }),
  );
}

function communityPresence(presence: { onlineUserIds: string[]; idleUserIds?: string[]; onlineCount: number; memberCount: number }) {
  return http.get(`${BASE}/api/presence/community/c-1`, () => HttpResponse.json(presence));
}

function noRooms() {
  return http.get(`${BASE}/api/channels/community/c-1`, () => HttpResponse.json([]));
}

/** The members of the group with this key (`online`, `offline`, `role:<id>`); none when it is hidden. */
function inGroup(members: { groups: { key: string; members: MemberSummary[] }[] }, key: string): MemberSummary[] {
  return members.groups.find((group) => group.key === key)?.members ?? [];
}

function renderMembers() {
  const queryClient = createTestQueryClient();
  const hook = renderHook(() => useCommunityMembers('c-1'), { wrapper: createTestWrapper({ queryClient }) });
  return { queryClient, ...hook };
}

describe('useCommunityMembers', () => {
  beforeEach(() => {
    resetCommunityPresenceThrottle();
  });

  it('groups by role (online members only), Online and Offline from members and bulk presence', async () => {
    server.use(
      memberPages(5, (n) => (n === 2 ? [memberRole, mod] : n === 4 ? [admin] : [memberRole])),
      bulkPresence({ 'user-1': true, 'user-2': true }),
      noRooms(),
    );
    const { result } = renderMembers();

    await waitFor(() => expect(result.current.status).toBe('success'));
    await waitFor(() => expect(inGroup(result.current, 'online')).toHaveLength(1));
    // Admin is hidden: its only member (user-4) is offline, so he is under Offline, role kept.
    expect(result.current.groups.map((g) => [g.key, g.title])).toEqual([
      ['role:r-mod', 'mod'],
      ['online', 'Online'],
      ['offline', 'Offline'],
    ]);
    expect(inGroup(result.current, 'role:r-mod').map((m) => [m.id, m.role, m.presence])).toEqual([['user-2', 'mod', 'online']]);
    expect(inGroup(result.current, 'offline').map((m) => [m.id, m.role, m.presence])).toEqual([
      ['user-3', null, 'offline'],
      ['user-4', 'admin', 'offline'],
      ['user-5', null, 'offline'],
    ]);
    expect(result.current.loadedAroundCount).toBe(2);
    expect(result.current.allLoaded).toBe(true);
    // Every page is loaded, so the count is the community's
    expect(result.current.aroundCount).toBe(2);
    expect(inGroup(result.current, 'online')[0]).toEqual({
      id: 'user-1',
      name: 'User 1',
      avatarFileId: 'file-1',
      role: null,
      colour: null,
      presence: 'online',
      statusText: null,
      lastSeen: '2026-11-15T10:00:00Z',
      inRoom: null,
    });
  });

  it('maps an idle member to away, keeps them in the Online group and counts them online', async () => {
    server.use(
      memberPages(3),
      bulkPresence({ 'user-1': true, 'user-2': true }, ['user-2']),
      communityPresence({ onlineUserIds: ['user-1', 'user-2'], idleUserIds: ['user-2'], onlineCount: 2, memberCount: 3 }),
      noRooms(),
    );
    const { result } = renderMembers();

    await waitFor(() => expect(result.current.status).toBe('success'));
    await waitFor(() => expect(inGroup(result.current, 'online')).toHaveLength(2));
    expect(inGroup(result.current, 'online').map((m) => [m.id, m.presence])).toEqual([
      ['user-1', 'online'],
      ['user-2', 'away'],
    ]);
    expect(inGroup(result.current, 'offline').map((m) => m.id)).toEqual(['user-3']);
    // Away is still online: counted in the loaded pages and in the community's "N online".
    expect(result.current.loadedAroundCount).toBe(2);
    expect(result.current.aroundCount).toBe(2);
  });

  it('shows the 250th member online after "Show more" (no 200-id presence cap)', async () => {
    const presenceRequests: string[] = [];
    server.use(
      memberPages(250),
      http.get(`${BASE}/api/presence/users/:userIds`, ({ params }) => {
        presenceRequests.push(String(params.userIds));
        return HttpResponse.json({ presence: { 'user-250': true }, idleUserIds: [] });
      }),
      noRooms(),
    );
    const { result } = renderMembers();
    await waitFor(() => expect(inGroup(result.current, 'offline').length + inGroup(result.current, 'online').length).toBe(100));
    expect(result.current.allLoaded).toBe(false);
    // One page of three: what is loaded is not the community, so no community-wide count
    expect(result.current.loadedAroundCount).toBe(0);
    expect(result.current.aroundCount).toBeNull();

    act(() => result.current.loadMore());
    await waitFor(() => expect(inGroup(result.current, 'offline').length + inGroup(result.current, 'online').length).toBe(200));
    act(() => result.current.loadMore());
    await waitFor(() => expect(inGroup(result.current, 'online').map((m) => m.id)).toEqual(['user-250']));
    expect(result.current.allLoaded).toBe(true);
    expect(result.current.aroundCount).toBe(1);
    expect(result.current.loadedAroundCount).toBe(1);
    // One bulk request, never a list of ids
    expect(new Set(presenceRequests)).toEqual(new Set(['bulk']));
  });

  it('takes aroundCount from the community presence endpoint before every page is loaded', async () => {
    server.use(
      memberPages(250),
      bulkPresence({ 'user-1': true }),
      communityPresence({ onlineUserIds: ['user-1', 'user-250'], idleUserIds: [], onlineCount: 2, memberCount: 250 }),
      noRooms(),
    );
    const { result } = renderMembers();

    await waitFor(() => expect(result.current.aroundCount).toBe(2));
    // One page of three: the community-wide count is right anyway...
    expect(result.current.allLoaded).toBe(false);
    expect(result.current.loadedAroundCount).toBe(1);
    // ...while the rows still read the bulk presence they always did.
    expect(inGroup(result.current, 'online').map((m) => m.id)).toEqual(['user-1']);
  });

  it('falls back to the loaded pages when the endpoint answers 404', async () => {
    // The shared handler answers 404: no community count.
    server.use(memberPages(120), bulkPresence({ 'user-1': true }), noRooms());
    const { result } = renderMembers();

    await waitFor(() => expect(inGroup(result.current, 'offline').length + inGroup(result.current, 'online').length).toBe(100));
    expect(result.current.aroundCount).toBeNull();

    act(() => result.current.loadMore());
    await waitFor(() => expect(result.current.allLoaded).toBe(true));
    expect(result.current.aroundCount).toBe(1);
    expect(result.current.loadedAroundCount).toBe(1);
  });

  it('asks the community presence endpoint once when it answers 404', async () => {
    let requests = 0;
    server.use(
      memberPages(3),
      bulkPresence({}),
      http.get(`${BASE}/api/presence/community/c-1`, () => {
        requests += 1;
        return HttpResponse.json({ statusCode: 404, message: 'Not Found', error: 'Not Found' }, { status: 404 });
      }),
      noRooms(),
    );
    const queryClient = createTestQueryClient();
    // Production retries once; no retry delay, so a retry would land at once.
    queryClient.setDefaultOptions({ queries: { retry: 1, retryDelay: 0 } });
    renderHook(() => useCommunityMembers('c-1'), { wrapper: createTestWrapper({ queryClient }) });

    const key = presenceControllerGetCommunityPresenceQueryKey({ path: { communityId: 'c-1' } });
    await waitFor(() => {
      const state = queryClient.getQueryState(key);
      expect(state?.status).toBe('error');
      expect(state?.fetchStatus).toBe('idle');
    });
    // A 404 never comes back: retrying only delays the page-based fallback.
    expect(requests).toBe(1);
  });

  it('falls back to the loaded pages and keeps the list working when the request fails', async () => {
    server.use(
      memberPages(3),
      bulkPresence({ 'user-1': true }),
      http.get(`${BASE}/api/presence/community/c-1`, () => HttpResponse.json({ message: 'down' }, { status: 500 })),
      noRooms(),
    );
    const { result } = renderMembers();

    await waitFor(() => expect(result.current.aroundCount).toBe(1));
    expect(result.current.allLoaded).toBe(true);
    expect(result.current.status).toBe('success');
  });

  it('refreshes the community count when a presence socket event arrives', async () => {
    let onlineCount = 1;
    server.use(
      memberPages(250),
      bulkPresence({ 'user-1': true }),
      http.get(`${BASE}/api/presence/community/c-1`, () =>
        HttpResponse.json({
          onlineUserIds: Array.from({ length: onlineCount }, (_, i) => `user-${i + 1}`),
          idleUserIds: [],
          onlineCount,
          memberCount: 250,
        }),
      ),
      noRooms(),
    );
    const { result, queryClient } = renderMembers();
    await waitFor(() => expect(result.current.aroundCount).toBe(1));

    onlineCount = 2;
    act(() => {
      handleUserOnline({ userId: 'user-250' } as never, queryClient);
    });

    await waitFor(() => expect(result.current.aroundCount).toBe(2));
  });

  it('refreshes the community count after a socket reconnect', async () => {
    let onlineCount = 1;
    server.use(
      memberPages(250),
      bulkPresence({ 'user-1': true }),
      http.get(`${BASE}/api/presence/community/c-1`, () =>
        HttpResponse.json({
          onlineUserIds: Array.from({ length: onlineCount }, (_, i) => `user-${i + 1}`),
          idleUserIds: [],
          onlineCount,
          memberCount: 250,
        }),
      ),
      noRooms(),
    );
    const { result, queryClient } = renderMembers();
    await waitFor(() => expect(result.current.aroundCount).toBe(1));

    onlineCount = 3;
    act(() => {
      handleReconnect(queryClient);
    });

    await waitFor(() => expect(result.current.aroundCount).toBe(3));
  });

  it('keeps every untouched row object across a presence event (memo’d rows skip it)', async () => {
    server.use(memberPages(3), bulkPresence({}), noRooms());
    const { result, queryClient } = renderMembers();
    await waitFor(() => expect(inGroup(result.current, 'offline')).toHaveLength(3));
    const [one, two, three] = inGroup(result.current, 'offline');

    act(() => {
      handleUserOnline({ userId: 'user-2' } as never, queryClient);
    });

    await waitFor(() => expect(inGroup(result.current, 'online').map((m) => m.id)).toEqual(['user-2']));
    expect(inGroup(result.current, 'online')[0]).not.toBe(two);
    expect(inGroup(result.current, 'offline')[0]).toBe(one);
    expect(inGroup(result.current, 'offline')[1]).toBe(three);
  });

  it('says which of this community’s rooms a member is in', async () => {
    const squad = createChannel({ id: 'vc-1', name: 'Squad Up', type: 'VOICE', communityId: 'c-1' });
    server.use(
      memberPages(2),
      bulkPresence({ 'user-1': true }),
      http.get(`${BASE}/api/channels/community/c-1`, () => HttpResponse.json([squad])),
      http.get(`${BASE}/api/channels/vc-1/voice-presence`, () =>
        HttpResponse.json({
          channelId: 'vc-1',
          count: 1,
          users: [{ id: 'user-1', username: 'user1', joinedAt: '2026-01-01T00:00:00Z', isDeafened: false, isServerMuted: false }],
        }),
      ),
    );
    const { result } = renderMembers();
    await waitFor(() => expect(inGroup(result.current, 'online')[0]?.inRoom).toBe('Squad Up'));
    expect(inGroup(result.current, 'offline')[0].inRoom).toBeNull();
  });

  it('reports an error and retries the request that failed', async () => {
    let fail = true;
    server.use(
      http.get(`${BASE}/api/membership/community/c-1`, () =>
        fail ? HttpResponse.json({ message: 'down' }, { status: 500 }) : HttpResponse.json({ members: [membership(1)] }),
      ),
      bulkPresence({}),
      noRooms(),
    );
    const { result } = renderMembers();
    await waitFor(() => expect(result.current.status).toBe('error'));
    fail = false;
    act(() => result.current.refetch());
    await waitFor(() => expect(inGroup(result.current, 'offline')).toHaveLength(1));
    expect(result.current.status).toBe('success');
  });
});

describe('useChannelMembers (the chat screen’s members)', () => {
  beforeEach(() => {
    resetCommunityPresenceThrottle();
  });

  function renderChannelMembers(channel: { id: string; isPrivate: boolean } | null) {
    const queryClient = createTestQueryClient();
    return renderHook(() => useChannelMembers('c-1', channel), { wrapper: createTestWrapper({ queryClient }) });
  }

  it('a public channel lists the community’s members', async () => {
    server.use(memberPages(3), bulkPresence({ 'user-1': true }), noRooms());
    const { result } = renderChannelMembers({ id: 'ch-1', isPrivate: false });
    await waitFor(() => expect(result.current.status).toBe('success'));
    await waitFor(() => expect(inGroup(result.current, 'online')).toHaveLength(1));
    expect([...inGroup(result.current, 'online'), ...inGroup(result.current, 'offline')].map((m) => m.id).sort()).toEqual(['user-1', 'user-2', 'user-3']);
  });

  it('a private channel lists only the people in it, never the rest of the community', async () => {
    const channelMembers = vi.fn();
    const communityMembers = vi.fn();
    server.use(
      http.get(`${BASE}/api/membership/community/c-1`, () => {
        communityMembers();
        return HttpResponse.json({ members: [] });
      }),
      bulkPresence({ 'user-2': true }),
      noRooms(),
      http.get(`${BASE}/api/channel-membership/channel/ch-staff`, () => {
        channelMembers();
        return HttpResponse.json([
          { id: 'cm-1', userId: 'user-2', channelId: 'ch-staff', joinedAt: '2026-01-01T00:00:00Z', user: membership(2).user },
          { id: 'cm-2', userId: 'user-4', channelId: 'ch-staff', joinedAt: '2026-01-01T00:00:00Z', user: membership(4).user },
        ]);
      }),
    );
    const { result } = renderChannelMembers({ id: 'ch-staff', isPrivate: true });
    await waitFor(() => expect(result.current.status).toBe('success'));
    await waitFor(() => expect(inGroup(result.current, 'online')).toHaveLength(1));
    expect(channelMembers).toHaveBeenCalled();
    expect(inGroup(result.current, 'online').map((m) => m.id)).toEqual(['user-2']);
    expect(inGroup(result.current, 'offline').map((m) => m.id)).toEqual(['user-4']);
    // No display roles in a private channel's list (as the old member list): no role groups.
    expect(result.current.groups.map((g) => g.key)).toEqual(['online', 'offline']);
    expect(result.current.allLoaded).toBe(true);
    expect(result.current.aroundCount).toBe(1);
    // A cold link to a private channel never asks for the community's roster.
    expect(communityMembers).not.toHaveBeenCalled();
  });

  const restrictedChannel = (restricted: boolean) =>
    http.get(`${BASE}/api/channels/community/c-1/permissions/me`, () =>
      HttpResponse.json({ communityId: 'c-1', channels: [{ channelId: 'ch-staff', view: true, restricted }] }),
    );

  it.each([
    ['private', true],
    ['with a role denied View', false],
  ])('a restricted channel (%s) lists who sees it, grouped by role, never the community', async (_name, isPrivate) => {
    const asked: string[] = [];
    server.use(
      restrictedChannel(true),
      http.get(`${BASE}/api/membership/community/c-1`, () => {
        asked.push('community');
        return HttpResponse.json({ members: [], continuationToken: undefined });
      }),
      http.get(`${BASE}/api/membership/channel/ch-staff/viewers`, () =>
        HttpResponse.json({ members: [membership(1, [mod]), membership(2)] }),
      ),
      bulkPresence({ 'user-1': true }),
      noRooms(),
    );
    const { result } = renderChannelMembers({ id: 'ch-staff', isPrivate });
    await waitFor(() => expect(result.current.status).toBe('success'));
    await waitFor(() => expect(result.current.groups.map((g) => g.title)).toEqual(['mod', 'Offline']));
    expect(result.current.aroundCount).toBe(1);
    expect(asked).toEqual([]);
  });

  it('a restricted channel with role styles lists only its viewers and never asks who of the community is online', async () => {
    const online = vi.fn();
    server.use(
      restrictedChannel(true),
      http.get(`${BASE}/api/roles/community/c-1/styles`, () =>
        HttpResponse.json({ roles: [{ id: 'r-mod', name: 'mod', position: 5, colour: '#ff0000', hoist: true, userIds: ['user-1', 'user-9'] }] }),
      ),
      http.get(`${BASE}/api/membership/community/c-1/online`, () => {
        online();
        return HttpResponse.json({ total: 0, truncated: false, members: [] });
      }),
      http.get(`${BASE}/api/membership/channel/ch-staff/viewers`, () => HttpResponse.json({ members: [membership(1), membership(2)] })),
      bulkPresence({ 'user-1': true, 'user-9': true }),
      noRooms(),
    );
    const { result } = renderChannelMembers({ id: 'ch-staff', isPrivate: true });
    await waitFor(() => expect(result.current.groups.map((g) => g.title)).toEqual(['mod', 'Offline']));
    expect(result.current.groups.flatMap((g) => g.members.map((m) => m.id))).toEqual(['user-1', 'user-2']);
    expect(inGroup(result.current, 'role:r-mod')[0].colour).toBe('#ff0000');
    expect(online).not.toHaveBeenCalled();
  });

  it('a private channel whose list fails reports an error', async () => {
    server.use(
      memberPages(2),
      bulkPresence({}),
      noRooms(),
      http.get(`${BASE}/api/channel-membership/channel/ch-staff`, () => HttpResponse.json({ message: 'no' }, { status: 500 })),
    );
    const { result } = renderChannelMembers({ id: 'ch-staff', isPrivate: true });
    await waitFor(() => expect(result.current.status).toBe('error'));
  });

  it('while the channel is not known (loading, or not in the reader’s list) it fetches and lists nobody', async () => {
    const communityMembers = vi.fn();
    const channelMembers = vi.fn();
    server.use(
      http.get(`${BASE}/api/membership/community/c-1`, () => {
        communityMembers();
        return HttpResponse.json({ members: [membership(1)] });
      }),
      http.get(`${BASE}/api/channel-membership/channel/:id`, () => {
        channelMembers();
        return HttpResponse.json([]);
      }),
      bulkPresence({}),
      noRooms(),
    );
    const { result } = renderChannelMembers(null);
    // Give any request the chance to go out.
    await new Promise((resolve) => setTimeout(resolve, 50));
    expect(result.current.status).toBe('pending');
    expect(result.current.groups).toEqual([]);
    expect(result.current.aroundCount).toBeNull();
    expect(communityMembers).not.toHaveBeenCalled();
    expect(channelMembers).not.toHaveBeenCalled();
  });
});

describe('member helpers', () => {
  it('computeDisplayRole skips the default Member role and picks the lowest position', () => {
    expect(computeDisplayRole([memberRole] as never)).toBeUndefined();
    expect(computeDisplayRole([memberRole, mod, admin] as never)).toEqual({ id: 'r-admin', name: 'admin', position: 1 });
    expect(computeDisplayRole(undefined)).toBeUndefined();
  });

  it('profileRoles lists every role but the default Member one, highest first, ties in server order', () => {
    const role = (name: string, position: number, isDefault = false) => ({ id: `r-${name}`, name, position, isDefault, actions: [], createdAt: '' });
    expect(profileRoles(undefined)).toEqual([]);
    expect(profileRoles([role('Member', 100, true)] as never)).toEqual([]);
    expect(
      profileRoles([role('Mod', 5), role('Member', 100, true), role('Community Admin', 10, true), role('Zeta', 5), role('Admin', 1)] as never),
    ).toEqual(['Admin', 'Mod', 'Zeta', 'Community Admin']);
    // A custom role that happens to be called Member is not the default one.
    expect(profileRoles([role('Member', 40)] as never)).toEqual(['Member']);
  });

  it('memberSince reads a date, and nothing for one it cannot read', () => {
    expect(memberSince('2025-03-14T12:00:00.000Z', 'en-US')).toBe('Mar 14, 2025');
    expect(memberSince('not a date')).toBe('');
  });

  it('keepIdentity reuses unchanged items and evicts the ones that left', () => {
    const a = { id: 'a', v: 1 };
    const b = { id: 'b', v: 1 };
    const first = keepIdentity([a, b], new Map(), (x, y) => x.v === y.v);
    const second = keepIdentity([{ id: 'a', v: 1 }, { id: 'c', v: 1 }], first.cache, (x, y) => x.v === y.v);
    expect(second.items[0]).toBe(a);
    expect([...second.cache.keys()]).toEqual(['a', 'c']);
  });

  describe('groupMembers', () => {
    const summary = (id: string, presence: 'online' | 'offline', name = id, role: string | null = null): MemberSummary => ({
      id, name, avatarFileId: null, role, presence, statusText: null, lastSeen: null, inRoom: null,
    });
    const entry = (member: MemberSummary, roleId: string | null = null, rolePosition: number | null = null) => ({
      summary: member,
      roleId,
      rolePosition,
    });

    it('counts every online member, role holders included, in the loaded count', () => {
      const grouped = groupMembers([
        entry(summary('h', 'online', 'h', 'Admin'), 'r-a', 1),
        entry(summary('x', 'offline')),
        entry(summary('o', 'online')),
      ]);
      expect(grouped.loadedAroundCount).toBe(2);
    });

    it('one group per role in the roles\' order, then Online, then Offline; a role group holds its online members', () => {
      const { groups } = groupMembers([
        entry(summary('m1', 'online', 'm1', 'Moderators'), 'r-m', 5),
        entry(summary('a1', 'online', 'a1', 'Admin'), 'r-a', 1),
        entry(summary('p1', 'online')),
        entry(summary('m2', 'online', 'm2', 'Moderators'), 'r-m', 5),
        entry(summary('z', 'offline')),
      ]);
      expect(groups.map((g) => [g.key, g.title, g.members.map((m) => m.id)])).toEqual([
        ['role:r-a', 'Admin', ['a1']],
        ['role:r-m', 'Moderators', ['m1', 'm2']],
        ['online', 'Online', ['p1']],
        ['offline', 'Offline', ['z']],
      ]);
    });

    it('a member shows under the group of their highest role: the display role it is given', () => {
      // `summarizeMembers` hands each member their display role (the lowest position); the group follows it.
      const entries = summarizeMembers(
        [membership(1, [memberRole, mod, admin]), membership(2, [memberRole, mod]), membership(3)] as never,
        { 'user-1': true, 'user-2': true, 'user-3': true },
        new Map(),
      );
      const { groups } = groupMembers(entries);
      expect(groups.map((g) => [g.title, g.members.map((m) => m.id)])).toEqual([
        ['admin', ['user-1']],
        ['mod', ['user-2']],
        ['Online', ['user-3']],
      ]);
    });

    it('offline members leave the role groups: all of them are under Offline, role kept, empty role groups hidden', () => {
      const { groups } = groupMembers([
        entry(summary('a1', 'offline', 'a1', 'Admin'), 'r-a', 1),
        entry(summary('m1', 'offline', 'm1', 'Moderators'), 'r-m', 5),
        entry(summary('p1', 'offline')),
      ]);
      expect(groups.map((g) => [g.key, g.members.map((m) => [m.id, m.role])])).toEqual([
        ['offline', [['a1', 'Admin'], ['m1', 'Moderators'], ['p1', null]]],
      ]);
    });

    it('sorts every group by display name, case-insensitively; empty groups are left out', () => {
      const names = (key: string, groups: { key: string; members: MemberSummary[] }[]) =>
        groups.find((g) => g.key === key)?.members.map((m) => m.name);
      const { groups } = groupMembers([
        entry(summary('1', 'online', 'bram')),
        entry(summary('2', 'online', 'Aiko')),
        entry(summary('3', 'online', 'Zed')),
        entry(summary('4', 'online', 'chlo')),
        entry(summary('5', 'offline', 'yara')),
        entry(summary('6', 'offline', 'Xavi')),
        entry(summary('7', 'offline', 'adam')),
        entry(summary('8', 'online', 'beth', 'Admin'), 'r-a', 1),
        entry(summary('9', 'online', 'Ann', 'Admin'), 'r-a', 1),
      ]);
      expect(names('online', groups)).toEqual(['Aiko', 'bram', 'chlo', 'Zed']);
      expect(names('offline', groups)).toEqual(['adam', 'Xavi', 'yara']);
      expect(names('role:r-a', groups)).toEqual(['Ann', 'beth']);
      expect(groupMembers([]).groups).toEqual([]);
      expect(groupMembers([entry(summary('1', 'online'))]).groups.map((g) => g.key)).toEqual(['online']);
    });

    it('two roles that share a position keep separate groups, ordered by name', () => {
      const { groups } = groupMembers([
        entry(summary('1', 'online', 'x', 'Zebras'), 'r-z', 3),
        entry(summary('2', 'online', 'y', 'Apes'), 'r-a', 3),
      ]);
      expect(groups.map((g) => g.title)).toEqual(['Apes', 'Zebras']);
    });
  });
});

describe('useProfileMembership', () => {
  const entry = {
    id: 'm-1',
    userId: 'u-1',
    communityId: 'c-1',
    joinedAt: '2025-03-14T12:00:00.000Z',
    roles: [{ id: 'r-a', name: 'Admin', position: 1, isDefault: false, actions: [], createdAt: '' }],
  };

  it('is pending until answered, then gives the roles; after a kick (200, then 404) it gives nothing', async () => {
    let member = true;
    server.use(
      http.get(`${BASE}/api/membership/community/c-1/user/u-1`, () =>
        member ? HttpResponse.json(entry) : HttpResponse.json({ statusCode: 404, message: 'Membership not found' }, { status: 404 }),
      ),
    );
    const queryClient = createTestQueryClient();
    const { result } = renderHook(() => useProfileMembership('c-1', 'u-1'), { wrapper: createTestWrapper({ queryClient }) });
    expect(result.current.pending).toBe(true);
    await waitFor(() => expect(result.current.membership?.roles).toEqual(['Admin']));
    expect(result.current.pending).toBe(false);

    member = false;
    await act(() => queryClient.invalidateQueries({ queryKey: [{ _id: 'membershipControllerFindOne' }] }));
    await waitFor(() => expect(result.current.membership).toBeUndefined());
    expect(result.current.pending).toBe(false);
  });

  it('outside a community asks nothing and is not pending', () => {
    const queryClient = createTestQueryClient();
    const { result } = renderHook(() => useProfileMembership(null, 'u-1'), { wrapper: createTestWrapper({ queryClient }) });
    expect(result.current).toEqual({ pending: false });
  });
});

describe('useCommunityMembers with role styles and the online list (#1285)', () => {
  it('groups and colours a late joiner who is not on the loaded page, and counts a truncated list', async () => {
    const late = membership(150);
    server.use(
      memberPages(150),
      bulkPresence({ 'user-1': true, 'user-150': true }),
      noRooms(),
      communityPresence({ onlineUserIds: ['user-1', 'user-150'], idleUserIds: [], onlineCount: 2000, memberCount: 3000 }),
      http.get(`${BASE}/api/roles/community/c-1/styles`, () =>
        HttpResponse.json({
          roles: [{ id: 'r-mod', name: 'mod', position: 5, colour: '#ff0000', hoist: true, userIds: ['user-150'] }],
        }),
      ),
      http.get(`${BASE}/api/membership/community/c-1/online`, () =>
        HttpResponse.json({
          total: 2000,
          truncated: true,
          members: [late, membership(1)].map((m) => ({ userId: m.userId, joinedAt: m.joinedAt, idle: false, user: m.user })),
        }),
      ),
    );
    const { result } = renderHook(() => useCommunityMembers('c-1'), {
      wrapper: createTestWrapper({ queryClient: createTestQueryClient() }),
    });
    await waitFor(() => expect(inGroup(result.current, 'role:r-mod').map((m) => m.id)).toEqual(['user-150']));
    expect(inGroup(result.current, 'role:r-mod')[0].colour).toBe('#ff0000');
    expect(inGroup(result.current, 'online').map((m) => m.id)).toEqual(['user-1']);
    await waitFor(() => expect(result.current.groups.find((g) => g.key === 'online')?.count).toBe(1999));
    expect(result.current.shownOnline).toBe(2);
    expect(inGroup(result.current, 'offline').every((m) => m.colour === null)).toBe(true);
  });
});

describe('groupMembers ordering cost (#1285)', () => {
  it('compares names with one shared collator, not a fresh one for every pair', () => {
    const spy = vi.spyOn(String.prototype, 'localeCompare');
    const entry = (id: string, name: string) => ({
      summary: { id, name, presence: 'online', role: null } as MemberSummary,
      rolePosition: null,
      roleId: null,
    });
    const { groups } = groupMembers([entry('3', 'bob'), entry('1', 'Zed'), entry('2', 'alice')]);
    expect(groups[0].members.map((m) => m.name)).toEqual(['alice', 'bob', 'Zed']);
    expect(spy.mock.calls.filter((call) => call.length > 1)).toEqual([]);
    spy.mockRestore();
  });
});
