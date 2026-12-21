/**
 * The Friends page's pure parts: the URL's tab, friends with presence, the pending lists, where you stand with
 * someone, request dates, the filter, a row's line and the header's summary.
 */
import { describe, expect, it, vi } from 'vitest';
import { renderHook, waitFor } from '@testing-library/react';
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

import {
  FRIENDS_ADD_PATH,
  friendsTabPath,
  friendsViewFromSearch,
  matchesFilter,
  relationships,
  requestWhen,
  toFriendPerson,
  toFriends,
  toPendingLists,
  useFriends,
} from '../../data/friends';
import type { UserPresence } from '../../data/presence';
import { friendLine, friendsSummary, peopleOn, requestsLabel } from '../../shell/lounge/pieces/friends/friendsModel';

const user = (id: string, username: string, extra: Record<string, unknown> = {}) => ({
  id,
  username,
  role: 'USER' as const,
  avatarUrl: null,
  bannerUrl: null,
  lastSeen: null,
  displayName: null,
  bio: null,
  status: null,
  ...extra,
});

describe('friends routes', () => {
  it('reads the tab and Add friend from the search, Online by default', () => {
    expect(friendsViewFromSearch('')).toEqual({ tab: 'online', adding: false });
    expect(friendsViewFromSearch('?tab=pending')).toEqual({ tab: 'pending', adding: false });
    expect(friendsViewFromSearch('?tab=nonsense')).toEqual({ tab: 'online', adding: false });
    expect(friendsViewFromSearch('?add=1')).toEqual({ tab: 'online', adding: true });
  });

  it('writes each tab, Online as the bare path', () => {
    expect(friendsTabPath('online')).toBe('/friends');
    expect(friendsTabPath('blocked')).toBe('/friends?tab=blocked');
    expect(FRIENDS_ADD_PATH).toBe('/friends?add=1');
  });
});

describe('friend data', () => {
  it('names a person by display name, else username; blank status and names are none', () => {
    expect(toFriendPerson(user('u1', 'aiko', { displayName: '  ', status: ' ' }))).toMatchObject({ name: 'aiko', statusText: null });
    expect(toFriendPerson(user('u1', 'mira', { displayName: 'Mira Okafor', status: 'heads down' }))).toMatchObject({
      name: 'Mira Okafor',
      statusText: 'heads down',
    });
  });

  it('puts online friends first, then by name, any case', () => {
    const list = [
      { ...user('u-z', 'zed'), friendshipId: 'f1' },
      { ...user('u-b', 'Bea'), friendshipId: 'f2' },
      { ...user('u-a', 'amy'), friendshipId: 'f3' },
    ];
    const friends = toFriends(list, { 'u-z': true });
    expect(friends.map((friend) => [friend.name, friend.online])).toEqual([
      ['zed', true],
      ['amy', false],
      ['Bea', false],
    ]);
  });

  it('maps an idle friend to away while keeping them online', () => {
    const friends = toFriends(
      [{ ...user('u-i', 'ivy'), friendshipId: 'f1' }, { ...user('u-a', 'amy'), friendshipId: 'f2' }],
      { 'u-i': true, 'u-a': true },
      ['u-i'],
    );
    expect(friends.map((friend) => [friend.name, friend.online, friend.presence])).toEqual([
      ['amy', true, 'online'],
      ['ivy', true, 'away'],
    ]);
  });

  it('counts an idle friend in the online count and lists them under Online', async () => {
    server.use(
      http.get('http://localhost:3000/api/friends', () =>
        HttpResponse.json([
          { ...user('u-i', 'ivy'), friendshipId: 'f1' },
          { ...user('u-o', 'oscar'), friendshipId: 'f2' },
        ]),
      ),
      http.get('http://localhost:3000/api/presence/users/bulk', () =>
        HttpResponse.json({ presence: { 'u-i': true, 'u-o': true }, idleUserIds: ['u-i'] }),
      ),
    );
    const { result } = renderHook(() => useFriends(), {
      wrapper: createTestWrapper({ queryClient: createTestQueryClient() }),
    });
    await waitFor(() => expect(result.current.friends).toHaveLength(2));
    expect(result.current.friends.find((friend) => friend.id === 'u-i')).toMatchObject({ online: true, presence: 'away' });
    expect(result.current.online).toBe(2);
  });

  it('splits requests into incoming (from the sender) and sent (to the receiver), newest first', () => {
    const me = user('me', 'alexk');
    const lists = toPendingLists({
      received: [
        { id: 'r1', userAId: 'u1', userBId: 'me', status: 'PENDING', createdAt: '2026-01-01T00:00:00Z', userA: user('u1', 'old'), userB: me },
        { id: 'r2', userAId: 'u2', userBId: 'me', status: 'PENDING', createdAt: '2026-01-05T00:00:00Z', userA: user('u2', 'new'), userB: me },
      ],
      sent: [{ id: 's1', userAId: 'me', userBId: 'u3', status: 'PENDING', createdAt: '2026-01-02T00:00:00Z', userA: me, userB: user('u3', 'them') }],
    });
    expect(lists.incoming.map((request) => request.person.name)).toEqual(['new', 'old']);
    expect(lists.sent).toEqual([expect.objectContaining({ friendshipId: 's1', person: expect.objectContaining({ name: 'them' }) })]);
    expect(toPendingLists(undefined)).toEqual({ incoming: [], sent: [] });
  });

  it('says where you stand with each person; blocked wins', () => {
    const friends = toFriends([{ ...user('u-f', 'friend'), friendshipId: 'f-1' }, { ...user('u-b', 'both'), friendshipId: 'f-2' }], {});
    const pending = {
      incoming: [{ friendshipId: 'r-in', person: toFriendPerson(user('u-in', 'in')), at: '' }],
      sent: [{ friendshipId: 'r-out', person: toFriendPerson(user('u-out', 'out')), at: '' }],
    };
    const map = relationships(friends, pending, [toFriendPerson(user('u-b', 'both'))]);
    expect(map.get('u-f')).toEqual({ relationship: 'friends', friendshipId: 'f-1' });
    expect(map.get('u-in')).toEqual({ relationship: 'received', friendshipId: 'r-in' });
    expect(map.get('u-out')).toEqual({ relationship: 'sent', friendshipId: 'r-out' });
    expect(map.get('u-b')).toEqual({ relationship: 'blocked', friendshipId: null });
    expect(map.get('u-nobody')).toBeUndefined();
  });

  it('dates a request in days', () => {
    const now = new Date(2026, 5, 10, 15, 0).getTime();
    expect(requestWhen(new Date(2026, 5, 10, 1, 0).toISOString(), now)).toBe('today');
    expect(requestWhen(new Date(2026, 5, 9, 23, 0).toISOString(), now)).toBe('yesterday');
    expect(requestWhen(new Date(2026, 5, 7, 12, 0).toISOString(), now)).toBe('3 days ago');
    expect(requestWhen(new Date(2026, 3, 1, 12, 0).toISOString(), now, 'en-GB')).toBe('1 Apr 2026');
    expect(requestWhen('not a date', now)).toBe('');
  });

  it('filters by name or username, any case', () => {
    const mira = toFriendPerson(user('u1', 'mokafor', { displayName: 'Mira Okafor' }));
    expect(matchesFilter(mira, '')).toBe(true);
    expect(matchesFilter(mira, 'MIRA')).toBe(true);
    expect(matchesFilter(mira, 'kafo')).toBe(true);
    expect(matchesFilter(mira, 'zed')).toBe(false);
  });
});

describe('friends words', () => {
  const friend = (extra: Record<string, unknown>) => ({
    ...toFriendPerson(user('u1', 'aiko')),
    friendshipId: 'f',
    online: false,
    presence: 'offline' as UserPresence,
    ...extra,
  });
  const now = Date.now();

  it("a row's line: status, else Online, else when seen, else Offline", () => {
    expect(friendLine(friend({ statusText: 'painting minis', online: true }), now)).toBe('painting minis');
    expect(friendLine(friend({ online: true }), now)).toBe('Online');
    expect(friendLine(friend({ online: true, presence: 'away' }), now)).toBe('Idle');
    expect(friendLine(friend({ lastSeen: new Date(now - 2 * 3_600_000).toISOString() }), now)).toBe('Seen 2h ago');
    expect(friendLine(friend({ lastSeen: null }), now)).toBe('Offline');
  });

  it('the header and counts', () => {
    expect(friendsSummary(7, 2)).toBe('7 online · 2 requests');
    expect(friendsSummary(1, 1)).toBe('1 online · 1 request');
    expect(friendsSummary(0, 0)).toBe('0 online');
    expect(peopleOn(1, 'moss.social')).toBe('1 person on moss.social');
    expect(peopleOn(5, 'moss.social')).toBe('5 people on moss.social');
    expect(requestsLabel(2)).toBe('2 friend requests');
  });
});
