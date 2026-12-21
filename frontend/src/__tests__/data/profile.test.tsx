import { describe, expect, it, vi } from 'vitest';
import { act, renderHook, waitFor } from '@testing-library/react';
import { http, HttpResponse } from 'msw';
import { server } from '../msw/server';
import { createTestQueryClient, createTestWrapper, createUser } from '../test-utils';

vi.mock('../../api-client/client.gen', async (importOriginal) => {
  const { createClient, createConfig } = await import('../../api-client/client');
  return {
    ...(await importOriginal<Record<string, unknown>>()),
    client: createClient(createConfig({ baseUrl: 'http://localhost:3000' })),
  };
});

import { friendState, toPublicProfile, useFriendship, useProfile, useStartConversation } from '../../data/profile';
import { useUserPresence } from '../../data/presence';

const API = 'http://localhost:3000/api';
const wrapper = () => createTestWrapper({ queryClient: createTestQueryClient() });

describe('toPublicProfile', () => {
  it('copies only the public fields, so a private one the server sent by mistake never reaches the screen', () => {
    const user = { ...createUser({ id: 'u-1', username: 'aiko', displayName: 'Aiko', bio: 'Hi', status: 'Away', avatarUrl: 'f-a', bannerUrl: 'f-b' }), hashedPassword: 'x', banned: true };
    const profile = toPublicProfile(user);
    expect(profile).toEqual({
      id: 'u-1',
      username: 'aiko',
      name: 'Aiko',
      displayName: 'Aiko',
      avatarFileId: 'f-a',
      bannerFileId: 'f-b',
      bio: 'Hi',
      status: 'Away',
    });
    expect(JSON.stringify(profile)).not.toMatch(/email|hashedPassword|banned|role|lastSeen/);
  });

  it('names someone without a display name by their username, and treats blank text as none', () => {
    expect(toPublicProfile({ id: 'u', username: 'bo', displayName: '  ', bio: '', status: null, avatarUrl: '' })).toMatchObject({
      name: 'bo',
      displayName: null,
      bio: null,
      status: null,
      avatarFileId: null,
      bannerFileId: null,
    });
  });
});

describe('friendState', () => {
  it.each([
    [undefined, 'unavailable'],
    [{ status: null, direction: null, friendshipId: null }, 'none'],
    [{ status: 'PENDING', direction: 'sent', friendshipId: 'f' }, 'sent'],
    [{ status: 'PENDING', direction: 'received', friendshipId: 'f' }, 'received'],
    [{ status: 'ACCEPTED', direction: null, friendshipId: 'f' }, 'friends'],
    [{ status: 'BLOCKED', direction: null, friendshipId: 'f' }, 'unavailable'],
  ] as const)('%j is %s', (status, state) => {
    expect(friendState(status)).toBe(state);
  });
});

describe('useProfile', () => {
  it('loads someone’s profile; your own is marked own', async () => {
    server.use(http.get(`${API}/users/:id`, ({ params }) =>
        HttpResponse.json(createUser({ id: params.id === 'profile' ? 'current-user-1' : String(params.id), username: 'testuser' })),
      ));
    const other = renderHook(() => useProfile('u-2'), { wrapper: wrapper() });
    expect(other.result.current.state).toBe('loading');
    await waitFor(() => expect(other.result.current).toMatchObject({ state: 'ready', own: false }));
    const own = renderHook(() => useProfile('current-user-1'), { wrapper: wrapper() });
    await waitFor(() => expect(own.result.current).toMatchObject({ state: 'ready', own: true }));
  });

  it('says not found for a 404, and offers a retry for another failure', async () => {
    server.use(http.get(`${API}/users/u-gone`, () => HttpResponse.json({ statusCode: 404, message: 'User not found' }, { status: 404 })));
    const gone = renderHook(() => useProfile('u-gone'), { wrapper: wrapper() });
    await waitFor(() => expect(gone.result.current.state).toBe('notFound'));

    let fail = true;
    server.use(
      http.get(`${API}/users/u-flaky`, () =>
        fail ? HttpResponse.json({ message: 'nope' }, { status: 500 }) : HttpResponse.json(createUser({ id: 'u-flaky' })),
      ),
    );
    const flaky = renderHook(() => useProfile('u-flaky'), { wrapper: wrapper() });
    await waitFor(() => expect(flaky.result.current.state).toBe('error'), { timeout: 8000 });
    fail = false;
    const current = flaky.result.current;
    act(() => {
      if (current.state === 'error') current.retry();
    });
    await waitFor(() => expect(flaky.result.current.state).toBe('ready'));
  }, 15000);

  it('asks nothing without a user id', () => {
    const { result } = renderHook(() => useProfile(null), { wrapper: wrapper() });
    expect(result.current.state).toBe('loading');
  });
});

describe('useFriendship', () => {
  it('sends a request when there is none, and accepts or cancels a pending one by its id', async () => {
    const calls: string[] = [];
    let status: Record<string, unknown> = { status: null, direction: null, friendshipId: null };
    server.use(
      http.get(`${API}/friends/status/u-2`, () => HttpResponse.json(status)),
      http.post(`${API}/friends/request/u-2`, () => {
        calls.push('request');
        status = { status: 'PENDING', direction: 'sent', friendshipId: 'f-1' };
        return HttpResponse.json({ id: 'f-1', status: 'PENDING' }, { status: 201 });
      }),
      http.delete(`${API}/friends/cancel/:id`, ({ params }) => {
        calls.push(`cancel ${String(params.id)}`);
        status = { status: 'PENDING', direction: 'received', friendshipId: 'f-2' };
        return HttpResponse.json({});
      }),
      http.post(`${API}/friends/accept/:id`, ({ params }) => {
        calls.push(`accept ${String(params.id)}`);
        status = { status: 'ACCEPTED', direction: null, friendshipId: 'f-2' };
        return HttpResponse.json({ id: 'f-2', status: 'ACCEPTED' }, { status: 201 });
      }),
    );
    const { result } = renderHook(() => useFriendship('u-2', true), { wrapper: wrapper() });
    await waitFor(() => expect(result.current.state).toBe('none'));
    await act(() => result.current.act());
    await waitFor(() => expect(result.current.state).toBe('sent'));
    await act(() => result.current.act());
    await waitFor(() => expect(result.current.state).toBe('received'));
    await act(() => result.current.act());
    await waitFor(() => expect(result.current.state).toBe('friends'));
    expect(calls).toEqual(['request', 'cancel f-1', 'accept f-2']);
  });

  it('is unavailable (no button) when not enabled, and a refused request rejects', async () => {
    const off = renderHook(() => useFriendship('u-2', false), { wrapper: wrapper() });
    expect(off.result.current.state).toBe('unavailable');

    server.use(
      http.get(`${API}/friends/status/u-3`, () => HttpResponse.json({ status: null, direction: null, friendshipId: null })),
      http.post(`${API}/friends/request/u-3`, () => HttpResponse.json({ message: 'Already friends' }, { status: 409 })),
    );
    const { result } = renderHook(() => useFriendship('u-3', true), { wrapper: wrapper() });
    await waitFor(() => expect(result.current.state).toBe('none'));
    await expect(result.current.act()).rejects.toBeDefined();
  });
});

describe('useStartConversation and useUserPresence', () => {
  it('opens a 1:1 with the person and resolves to its id', async () => {
    let body: unknown;
    server.use(
      http.post(`${API}/direct-messages`, async ({ request }) => {
        body = await request.json();
        return HttpResponse.json({ id: 'dm-9' }, { status: 201 });
      }),
    );
    const { result } = renderHook(() => useStartConversation(), { wrapper: wrapper() });
    let id = '';
    await act(async () => {
      id = await result.current.start('u-2');
    });
    expect(id).toBe('dm-9');
    expect(body).toEqual({ userIds: ['u-2'], isGroup: false });
  });

  it('reads one person’s presence, including idle as away', async () => {
    server.use(
      http.get(`${API}/presence/user/u-2`, () => HttpResponse.json({ userId: 'u-2', isOnline: true, status: 'online' })),
      http.get(`${API}/presence/user/u-3`, () => HttpResponse.json({ userId: 'u-3', isOnline: true, status: 'idle' })),
      http.get(`${API}/presence/user/u-4`, () => HttpResponse.json({ userId: 'u-4', isOnline: true })),
    );
    const online = renderHook(() => useUserPresence('u-2', true), { wrapper: wrapper() });
    await waitFor(() => expect(online.result.current).toBe('online'));
    const away = renderHook(() => useUserPresence('u-3', true), { wrapper: wrapper() });
    await waitFor(() => expect(away.result.current).toBe('away'));
    // An old server sends no status: online when isOnline.
    const old = renderHook(() => useUserPresence('u-4', true), { wrapper: wrapper() });
    await waitFor(() => expect(old.result.current).toBe('online'));
  });
});
