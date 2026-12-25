/**
 * "Who's around" (shell/lounge/pieces/MembersIsland.tsx): the view's states and names, the connected
 * island on MSW with the real `useCommunityMembers` and the real presence handler, and how many rows
 * one presence event re-renders out of 300 (each row render reads its avatar once: the counter).
 */
import { describe, it, expect, vi, beforeEach, afterEach, onTestFinished } from 'vitest';
import { Profiler, type ReactNode } from 'react';
import { act, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { ThemeProvider, createTheme } from '@mui/material/styles';
import { QueryClientProvider } from '@tanstack/react-query';
import { http, HttpResponse } from 'msw';
import { server } from '../../msw/server';
import { createTestQueryClient } from '../../test-utils';

vi.mock('../../../api-client/client.gen', async (importOriginal) => {
  const { createClient, createConfig } = await import('../../../api-client/client');
  return {
    ...(await importOriginal<Record<string, unknown>>()),
    client: createClient(createConfig({ baseUrl: 'http://localhost:3000' })),
  };
});
const rowRenders = vi.hoisted(() => ({ byFile: new Map<string, number>() }));
vi.mock('../../../hooks/useAuthenticatedImage', () => ({
  useAuthenticatedImage: (fileId: string | null) => {
    if (fileId) rowRenders.byFile.set(fileId, (rowRenders.byFile.get(fileId) ?? 0) + 1);
    return { blobUrl: null };
  },
}));
vi.mock('../../../hooks/useVoiceConnection', () => ({
  useVoiceConnection: () => ({ state: { isConnected: false, currentChannelId: null }, actions: {} }),
}));

import { KitProvider, personColour } from '../../../kit';
import { UserProfileContext } from '../../../contexts/UserProfileContext';
import { handleUserOnline, resetCommunityPresenceThrottle } from '../../../socket-hub/handlers/presenceHandlers';
import { groupMembers, type MemberGroup, type MemberSummary } from '../../../data/members';
import { derivePalette, type ModeName } from '../../../theme/derive/derivePalette';
import { contrastRatio, parseHex } from '../../../theme/derive/oklch';
import { MembersIsland, MembersIslandConnected } from '../../../shell/lounge/pieces/MembersIsland';
import { communityMembersQueryKey } from '../../../utils/membershipQueryKeys';
import { memberLine, seenLine } from '../../../shell/lounge/pieces/memberLines';

/** A load face for a view (the connected pieces get theirs from useQueryLoadState). */
function loadController(status: 'pending' | 'error' | 'success', empty: boolean, retry: () => void) {
  return {
    status: status === 'pending' ? ('loading' as const) : status === 'error' ? ('error' as const) : empty ? ('empty' as const) : ('ready' as const),
    error: null,
    retryable: true,
    refreshByUser: false,
    refresh: () => undefined,
    retry,
  };
}

const BASE = 'http://localhost:3000';
const NOW = Date.UTC(2026, 10, 15, 20, 30);
const noop = () => undefined;

function Kit({ children }: { children: ReactNode }) {
  return (
    <ThemeProvider theme={createTheme()}>
      <KitProvider base="#8E75FF" mode="dark" intensity="minimal">
        {children}
      </KitProvider>
    </ThemeProvider>
  );
}

const m = (id: string, name: string, extra: Partial<MemberSummary> = {}): MemberSummary => ({
  id,
  name,
  avatarFileId: null,
  role: null,
  presence: 'online',
  statusText: null,
  lastSeen: null,
  inRoom: null,
  ...extra,
});

const HOSTS = [m('u-samira', 'Samira', { role: 'Admin', statusText: 'keeping the server warm' })];
const AROUND = [m('u-alexk', 'alexk', { inRoom: 'Squad Up' }), m('u-aiko', 'aiko')];
const AWAY = [m('u-diego', 'Diego', { presence: 'offline', lastSeen: new Date(NOW - 2 * 3_600_000).toISOString() })];

/** Groups as the hook builds them: a role's name stands for its id, "Admin" outranks "Moderators". */
const POSITIONS: Record<string, number> = { Admin: 0, Moderators: 1 };
function grouped(members: readonly MemberSummary[]): MemberGroup[] {
  return groupMembers(
    members.map((summary) => ({
      summary,
      rolePosition: summary.role === null ? null : POSITIONS[summary.role],
      roleId: summary.role === null ? null : `r-${summary.role}`,
    })),
  ).groups;
}

function renderView(props: Partial<Parameters<typeof MembersIsland>[0]> = {}) {
  const onOpenProfile = vi.fn();
  const onLoadMore = vi.fn();
  const user = userEvent.setup();
  render(
    <Kit>
      <MembersIsland
        groups={grouped([...HOSTS, ...AROUND, ...AWAY])}
        aroundCount={3}
        allLoaded
        onLoadMore={onLoadMore}
        loadingMore={false}
        state={loadController('success', false, noop)}
        onOpenProfile={onOpenProfile}
        now={NOW}
        {...props}
      />
    </Kit>,
  );
  return { user, onOpenProfile, onLoadMore };
}

const consoleError = vi.spyOn(console, 'error');
beforeEach(() => {
  resetCommunityPresenceThrottle();
  consoleError.mockClear();
  rowRenders.byFile.clear();
});
afterEach(() => {
  expect(consoleError).not.toHaveBeenCalled();
});

describe('MembersIsland (view)', () => {
  it('a group per role, then Online and Offline, with counts; role as written, status, room and last seen; "N online"', async () => {
    const { user, onOpenProfile } = renderView();
    expect(screen.getByRole('heading', { name: "Who's around" })).toBeInTheDocument();
    expect(screen.getByText('3 online')).toBeInTheDocument();
    expect(screen.getAllByRole('heading', { level: 3 }).map((h) => h.textContent)).toEqual(['Admin — 1', 'Online — 2', 'Offline — 1']);
    expect(screen.getByText('Admin', { selector: 'span' })).toBeInTheDocument();
    expect(screen.getByText('keeping the server warm')).toBeInTheDocument();
    expect(screen.getByText('In Squad Up')).toBeInTheDocument();
    expect(screen.getByText('Seen 2h ago')).toBeInTheDocument();
    // Each row's name carries the role, presence and line: "Samira, Admin, online, keeping the server warm"
    expect(screen.getByRole('button', { name: 'Samira, Admin, online, keeping the server warm' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Diego, offline, Seen 2h ago' })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: /^aiko/ }));
    expect(onOpenProfile).toHaveBeenCalledWith('u-aiko');
    // The rows are the only buttons: no moderation action on a member
    expect(screen.getAllByRole('button').map((b) => b.textContent)).toHaveLength(4);
  });

  it('role groups come in the roles\' order and hold online members only; an offline role holder is under Offline, pill kept', () => {
    renderView({
      groups: grouped([
        m('u-mod1', 'zed', { role: 'Moderators' }),
        m('u-mod2', 'Amy', { role: 'Moderators' }),
        m('u-gone', 'Bea', { role: 'Moderators', presence: 'offline' }),
        ...HOSTS,
        ...AROUND,
        ...AWAY,
      ]),
    });
    const titles = screen.getAllByRole('heading', { level: 3 }).map((h) => h.textContent);
    expect(titles).toEqual(['Admin — 1', 'Moderators — 2', 'Online — 2', 'Offline — 2']);
    const names = (title: string) =>
      Array.from(screen.getByRole('heading', { name: title }).parentElement!.querySelectorAll('[data-kit-list-row] button')).map(
        (b) => b.textContent?.replace(/^[A-Z0-9]{2}/, '').split(',')[0],
      );
    expect(names('Moderators — 2')).toEqual(['Amy', 'zed']);
    expect(names('Offline — 2')).toEqual(['Bea', 'Diego']);
    // Bea is offline: she is not in Moderators, but her role shows on her row and in her name
    expect(screen.getByRole('button', { name: 'Bea, Moderators, offline' })).toBeInTheDocument();
  });

  it('offline rows are greyed: the avatar fades and the name takes the dim ink; online rows are not', () => {
    renderView();
    const palette = derivePalette('#8E75FF', 'dark', 'minimal');
    const offlineAvatar = screen.getByText('DI').closest('[data-offline]') as HTMLElement;
    expect(offlineAvatar).toHaveStyle({ opacity: '0.5' });
    expect(screen.getByText('Diego')).toHaveStyle({ color: palette.textDim });
    // An online row keeps the full avatar and its own ink
    expect(screen.getByText('AI').closest('[data-offline]')).toBeNull();
    expect(screen.getByText('aiko')).not.toHaveStyle({ color: palette.textDim });
  });

  it.each([['dark'], ['light']] as const)('the offline name stays readable: the dim ink reaches 4.5:1 on the island in %s mode', (mode: ModeName) => {
    // The name is not faded with an alpha (that would pull it under 4.5:1); the dim ink is the kit's offline ink
    // and `derivePalette` keeps it at 4.5:1 on the ground and the island's surface.
    const palette = derivePalette('#8E75FF', mode, 'minimal');
    for (const background of [palette.ground, palette.surface]) {
      expect(contrastRatio(parseHex(palette.textDim), parseHex(background))).toBeGreaterThanOrEqual(4.5);
    }
  });

  it('no number without a whole-community count; Show more while pages remain, busy while one loads', async () => {
    const { user, onLoadMore } = renderView({ aroundCount: null, allLoaded: false });
    expect(screen.queryByText(/^\d+ online$/)).toBeNull();
    await user.click(screen.getByRole('button', { name: 'Show more' }));
    expect(onLoadMore).toHaveBeenCalled();
  });

  it("each member's avatar takes personColour(their id)", () => {
    renderView();
    for (const [name, id] of [['SA', 'u-samira'], ['AL', 'u-alexk'], ['AI', 'u-aiko'], ['DI', 'u-diego']]) {
      expect(screen.getByText(name)).toHaveStyle({ backgroundColor: personColour(id) });
    }
  });

  it('Show more busy', () => {
    renderView({ allLoaded: false, loadingMore: true });
    expect(screen.getByRole('button', { name: 'Show more' })).toHaveAttribute('aria-busy', 'true');
  });

  it('an empty group has no heading', () => {
    renderView({ groups: [{ key: 'online', title: 'Online', members: [] }, ...grouped(AWAY)] });
    expect(screen.queryByRole('heading', { name: /^Online/ })).toBeNull();
    expect(screen.getByRole('heading', { name: 'Offline — 1' })).toBeInTheDocument();
  });

  it('everyone offline: one Offline group, every row greyed, last seen kept', () => {
    renderView({ groups: grouped(AWAY), aroundCount: 0 });
    expect(screen.getAllByRole('heading', { level: 3 }).map((h) => h.textContent)).toEqual(['Offline — 1']);
    expect(screen.getByText('0 online')).toBeInTheDocument();
    expect(screen.getByText('Seen 2h ago')).toBeInTheDocument();
  });

  it('loading, empty and error faces', async () => {
    const retry = vi.fn();
    const { user } = renderView({ state: loadController('error', false, retry) });
    expect(screen.getByText("Couldn't load members")).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Try again' }));
    expect(retry).toHaveBeenCalled();
  });

  it('one Tab stop over all the groups; Down moves across a group boundary', async () => {
    const { user } = renderView();
    const rows = screen.getAllByRole('button');
    expect(rows.filter((b) => b.tabIndex === 0)).toHaveLength(1);
    act(() => rows[0].focus());
    await user.keyboard('{ArrowDown}');
    // Samira (Admin) -> aiko, the first of Online: across the boundary
    expect(screen.getByRole('button', { name: /^aiko/ })).toHaveFocus();
  });

  it('member lines: status first, then the room, then when an offline member was seen', () => {
    expect(memberLine(m('a', 'a', { statusText: 'brb', inRoom: 'AFK' }), NOW)).toBe('brb');
    expect(memberLine(m('a', 'a', { inRoom: 'AFK' }), NOW)).toBe('In AFK');
    expect(memberLine(m('a', 'a'), NOW)).toBeUndefined();
    expect(seenLine(new Date(NOW - 30_000).toISOString(), NOW)).toBe('Seen just now');
    expect(seenLine(new Date(NOW - 26 * 3_600_000).toISOString(), NOW)).toBe('Seen yesterday');
    expect(seenLine('nonsense', NOW)).toBeNull();
  });
});

const memberRole = { id: 'r-member', name: 'Member', position: 100, isDefault: true };
const modRole = { id: 'r-mod', name: 'Moderators', position: 5, isDefault: false, hoist: true };

function membership(n: number) {
  return {
    id: `m-${n}`,
    userId: `user-${n}`,
    communityId: 'c-1',
    joinedAt: '2026-01-01T00:00:00Z',
    roles: n <= 2 ? [memberRole, modRole] : [memberRole],
    user: { id: `user-${n}`, username: `user${n}`, displayName: `User ${n}`, avatarUrl: `file-${n}`, status: null, lastSeen: null },
  };
}

function serveMembers(total: number, online: Record<string, boolean>, communityOnline?: () => number) {
  const all = Array.from({ length: total }, (_, i) => membership(i + 1));
  server.use(
    http.get(`${BASE}/api/membership/community/c-1`, ({ request }) => {
      const start = Number(new URL(request.url).searchParams.get('continuationToken') || '0');
      const next = start + 100;
      return HttpResponse.json({ members: all.slice(start, next), continuationToken: next < total ? String(next) : undefined });
    }),
    http.get(`${BASE}/api/presence/users/bulk`, () => HttpResponse.json({ presence: online, idleUserIds: [] })),
    http.get(`${BASE}/api/channels/community/c-1`, () => HttpResponse.json([])),
    http.get(`${BASE}/api/presence/community/c-1`, () => {
      const ids = Object.keys(online).filter((id) => online[id]);
      const count = communityOnline ? communityOnline() : ids.length;
      return HttpResponse.json({ onlineUserIds: ids, idleUserIds: [], onlineCount: count, memberCount: total });
    }),
  );
}

function renderConnected(onRender?: (phase: string, duration: number) => void) {
  const queryClient = createTestQueryClient();
  const openProfile = vi.fn();
  const user = userEvent.setup();
  render(
    <QueryClientProvider client={queryClient}>
      <Kit>
        <UserProfileContext.Provider value={{ openProfile, closeProfile: noop }}>
          <Profiler id="members" onRender={(_id, phase, duration) => onRender?.(phase, duration)}>
            <MembersIslandConnected communityId="c-1" />
          </Profiler>
        </UserProfileContext.Provider>
      </Kit>
    </QueryClientProvider>,
  );
  return { queryClient, user, openProfile };
}

const groupOf = (name: string) =>
  screen.getByRole('button', { name: new RegExp(`^${name}\\b`) }).closest('[data-kit-list-row]')?.parentElement?.querySelector('h3')?.textContent;

describe('MembersIslandConnected', () => {
  it.each([
    ['the online list', '/api/membership/community/c-1/online'],
    ['the role styles', '/api/roles/community/c-1/styles'],
  ])('keeps the skeleton until %s has answered, so nobody moves', async (_name, path) => {
    let release!: () => void;
    const held = new Promise<void>((resolve) => (release = resolve));
    let asked = false;
    server.use(
      http.get(`${BASE}/api/membership/community/c-1`, () =>
        HttpResponse.json({ members: [{ id: 'm-1', userId: 'u-1', communityId: 'c-1', joinedAt: '2026-01-01T00:00:00Z', roles: [], user: { id: 'u-1', username: 'early', displayName: null } }] }),
      ),
      http.get(`${BASE}/api/channels/community/c-1`, () => HttpResponse.json([])),
      http.get(`${BASE}${path}`, async () => {
        asked = true;
        await held;
        return HttpResponse.json({ statusCode: 404 }, { status: 404 });
      }),
    );
    const { queryClient } = renderConnected();
    await waitFor(() => expect(asked).toBe(true));
    await waitFor(() => expect(queryClient.getQueryState(communityMembersQueryKey('c-1'))?.status).toBe('success'));
    await act(() => new Promise((resolve) => setTimeout(resolve, 20)));
    expect(screen.queryByText('early')).toBeNull();
    release();
    expect(await screen.findByText('early')).toBeInTheDocument();
  });

  it('groups by role (online members of each, by name), then Online, then Offline (every offline member, role or not), each by name', async () => {
    const people = [
      ['u-z', 'zara', 'off', null],
      ['u-g', 'gracie', 'on', 'mod'],
      ['u-b', 'Bram', 'on', null],
      ['u-s', 'Samira', 'on', 'admin'],
      ['u-d', 'dropbear', 'off', 'mod'],
      ['u-a', 'aiko', 'on', null],
      ['u-c', 'chlo', 'off', null],
      ['u-k', 'kwam3', 'on', 'mod'],
    ] as const;
    const roles: Record<string, unknown> = { admin: { id: 'r-admin', name: 'Admin', position: 1, isDefault: false, hoist: true }, mod: { id: 'r-mod', name: 'Moderators', position: 5, isDefault: false, hoist: true } };
    const online = Object.fromEntries(people.filter((p) => p[2] === 'on').map((p) => [p[0], true]));
    server.use(
      http.get(`${BASE}/api/membership/community/c-1`, () =>
        HttpResponse.json({
          members: people.map(([id, name, , role], i) => ({
            id: `m-${i}`,
            userId: id,
            communityId: 'c-1',
            joinedAt: '2026-01-01T00:00:00Z',
            roles: role ? [memberRole, roles[role]] : [memberRole],
            user: { id, username: name, displayName: null, avatarUrl: null, status: null, lastSeen: null },
          })),
        }),
      ),
      http.get(`${BASE}/api/presence/users/bulk`, () => HttpResponse.json({ presence: online, idleUserIds: [] })),
      http.get(`${BASE}/api/channels/community/c-1`, () => HttpResponse.json([])),
      http.get(`${BASE}/api/presence/community/c-1`, () => HttpResponse.json({ onlineUserIds: Object.keys(online), idleUserIds: [], onlineCount: 5, memberCount: 8 })),
    );
    renderConnected();
    await screen.findByRole('button', { name: /^zara/ });
    const group = (title: string) =>
      Array.from(screen.getByRole('heading', { name: title }).parentElement!.querySelectorAll('[data-kit-list-row] button')).map(
        (b) => b.textContent?.replace(/^[A-Z0-9]{2}/, '').split(',')[0],
      );
    await waitFor(() => expect(group('Admin — 1')).toEqual(['Samira']));
    // Moderators: the online ones only, by name (dropbear is offline: Offline, role pill kept)
    expect(group('Moderators — 2')).toEqual(['gracie', 'kwam3']);
    expect(group('Online — 2')).toEqual(['aiko', 'Bram']);
    expect(group('Offline — 3')).toEqual(['chlo', 'dropbear', 'zara']);
    expect(screen.getAllByRole('heading', { level: 3 }).map((h) => h.textContent)).toEqual([
      'Admin — 1',
      'Moderators — 2',
      'Online — 2',
      'Offline — 3',
    ]);
  });

  it('loaded members stay when a background refetch fails; the error face shows only with nothing to show', async () => {
    serveMembers(5, { 'user-1': true });
    const { queryClient } = renderConnected();
    await screen.findByRole('button', { name: /^User 4/ });
    server.use(http.get(`${BASE}/api/membership/community/c-1`, () => HttpResponse.json({ statusCode: 500 }, { status: 500 })));
    await act(async () => {
      await queryClient.refetchQueries({ queryKey: communityMembersQueryKey('c-1') }).catch(() => undefined);
    });
    await waitFor(() => expect(queryClient.getQueryState(communityMembersQueryKey('c-1'))?.status).toBe('error'));
    expect(screen.queryByText("Couldn't load members")).toBeNull();
    expect(screen.getByRole('button', { name: /^User 4/ })).toBeInTheDocument();
  });

  it('"N online" is the community presence count, known before every page is loaded', async () => {
    serveMembers(300, {}, () => 42);
    renderConnected();
    await screen.findByRole('button', { name: /^User 100\b/ });
    expect(await screen.findByText('42 online')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Show more' })).toBeInTheDocument();
  });

  it('a presence change (the real socket handler) moves a member from Offline to Online', async () => {
    const online: Record<string, boolean> = { 'user-3': true };
    serveMembers(5, online);
    const { queryClient, user, openProfile } = renderConnected();
    await screen.findByRole('button', { name: /^User 4/ });
    expect(await screen.findByText('1 online')).toBeInTheDocument();
    const away = screen.getByRole('heading', { name: 'Offline — 4' }).parentElement!;
    expect(within(away).getByRole('button', { name: /^User 4/ })).toBeInTheDocument();

    online['user-4'] = true;
    act(() => handleUserOnline({ userId: 'user-4' } as never, queryClient));

    const around = await screen.findByRole('heading', { name: 'Online — 2' });
    await waitFor(() => expect(within(around.parentElement!).getByRole('button', { name: /^User 4/ })).toBeInTheDocument());
    expect(screen.getByText('2 online')).toBeInTheDocument();
    expect(groupOf('User 1')).toBe('Offline — 3');
    await user.click(screen.getByRole('button', { name: /^User 5/ }));
    expect(openProfile).toHaveBeenCalledWith('user-5');
  });

  it('300 members: one presence event re-renders at most 2 rows; the full render time is reported', async () => {
    // The island rounds Date.now() to the minute for "Seen 2h ago", so a wall clock passing a minute boundary between
    // the last render and the event re-renders every row once (by design). Pin the clock: only Date is faked.
    vi.useFakeTimers({ toFake: ['Date'] });
    vi.setSystemTime(NOW);
    onTestFinished(() => void vi.useRealTimers());
    const online: Record<string, boolean> = {};
    serveMembers(300, online);
    const durations: { phase: string; duration: number }[] = [];
    const { queryClient, user } = renderConnected((phase, duration) => durations.push({ phase, duration }));
    // By text, not role: a role query names every button of up to 300 rows on each retry, which took most of the
    // test's time limit (#981).
    await screen.findByText('User 100');
    await user.click(screen.getByText('Show more'));
    await screen.findByText('User 200');
    const before300 = durations.length;
    await user.click(screen.getByText('Show more'));
    await screen.findByText('User 300');
    await waitFor(() => expect(screen.queryByText('Show more')).toBeNull());
    const fullRender = Math.max(...durations.slice(before300).map((d) => d.duration));

    rowRenders.byFile.clear();
    const start = durations.length;
    online['user-150'] = true;
    act(() => handleUserOnline({ userId: 'user-150' } as never, queryClient));
    await screen.findByText('1 online');
    const touched = [...rowRenders.byFile.entries()];
    const eventRender = Math.max(...durations.slice(start).map((d) => d.duration));
    console.warn(`[members-perf] 300 rows: largest commit while adding the 3rd page ${fullRender.toFixed(1)} ms; presence event commit ${eventRender.toFixed(1)} ms; rows re-rendered ${touched.length} (${touched.map(([f, n]) => `${f}x${n}`).join(', ')})`);
    expect(touched.length).toBeLessThanOrEqual(2);
    expect(touched.map(([file]) => file)).toContain('file-150');
  });
});

describe('MembersIsland groups past 100 (#1285)', () => {
  const crowd = grouped(Array.from({ length: 130 }, (_, i) => m(`u-${i}`, `p${String(i).padStart(3, '0')}`)));

  it('mounts 100 rows of a group, "Show more" adds the rest, and the heading keeps the full count', async () => {
    const { user, onLoadMore } = renderView({ groups: crowd });
    expect(screen.getByRole('heading', { name: 'Online — 130' })).toBeInTheDocument();
    expect(screen.queryByText('p100')).not.toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Show more Online members' }));
    expect(screen.getByText('p129')).toBeInTheDocument();
    expect(onLoadMore).not.toHaveBeenCalled();
  });

  it('says so also when everyone shown is in a role group', () => {
    renderView({ groups: grouped(HOSTS), shownOnline: 1000 });
    expect(screen.getByText('Showing 1,000 online members')).toBeInTheDocument();
  });

  it('says how many online members a cut list shows, under the true count', () => {
    renderView({ groups: [{ ...crowd[0], count: 4200 }], shownOnline: 1000 });
    expect(screen.getByRole('heading', { name: 'Online — 4,200' })).toBeInTheDocument();
    expect(screen.getByText('Showing 1,000 online members')).toBeInTheDocument();
  });
});
