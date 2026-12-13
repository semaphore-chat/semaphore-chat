/**
 * A 1:1 DM with someone the reader blocked (#1259): the composer's notice, and who counts as the blocked partner
 * (the other member of a 1:1, never a group DM or a channel).
 */
import { describe, expect, it, vi } from 'vitest';
import { act, renderHook, waitFor } from '@testing-library/react';
import { QueryClientProvider } from '@tanstack/react-query';
import type { ReactNode } from 'react';
import { http, HttpResponse } from 'msw';
import { server } from '../../msw/server';
import { createTestQueryClient } from '../../test-utils';
import { BLOCKED_DM_NOTICE, composerNotice } from '../../../data/chat/useChannelComposer';
import { dmPartnerId, useDmBlockedPartner } from '../../../data/chat/useDmBlockedPartner';
import { useDmGroup } from '../../../hooks/useDmGroup';

vi.mock('../../../api-client/client.gen', async (importOriginal) => {
  const { createClient, createConfig } = await import('../../../api-client/client');
  return {
    ...(await importOriginal<Record<string, unknown>>()),
    client: createClient(createConfig({ baseUrl: 'http://localhost:3000' })),
  };
});
vi.mock('../../../hooks/useCurrentUser', () => ({ useCurrentUser: () => ({ user: { id: 'me', username: 'alexk' } }) }));

const API = 'http://localhost:3000/api';
const AT = '2026-01-01T00:00:00.000Z';
const member = (id: string) => ({ id: `m-${id}`, userId: id, joinedAt: AT, user: { id, username: id, displayName: null, avatarUrl: null } });
const oneToOne = { id: 'dm-1', isGroup: false, name: null, createdAt: AT, members: [member('me'), member('u-troll')], lastMessage: null };
const group = { ...oneToOne, id: 'dm-g', isGroup: true, members: [member('me'), member('u-troll'), member('u-aiko')] };

function wrapper({ children }: { children: ReactNode }) {
  return <QueryClientProvider client={createTestQueryClient()}>{children}</QueryClientProvider>;
}

function serve(blocked: Record<string, boolean>) {
  const asked: string[] = [];
  const groups: string[] = [];
  server.use(
    http.get(`${API}/direct-messages/:id`, ({ params }) => {
      groups.push(String(params.id));
      return params.id === 'dm-1' ? HttpResponse.json(oneToOne) : params.id === 'dm-g' ? HttpResponse.json(group) : HttpResponse.json({}, { status: 404 });
    }),
    http.get(`${API}/users/blocked/:userId`, ({ params }) => {
      asked.push(String(params.userId));
      return HttpResponse.json({ blocked: blocked[String(params.userId)] === true });
    }),
  );
  return { asked, groups };
}

describe('composerNotice', () => {
  it('a blocked 1:1 partner: the blocked notice, naming the partner to unblock', () => {
    expect(composerNotice({ state: 'ok' }, { partnerId: 'u-troll' })).toEqual({
      kind: 'blocked',
      text: "You can't send messages to a user you blocked.",
      partnerId: 'u-troll',
    });
    expect(BLOCKED_DM_NOTICE).toBe("You can't send messages to a user you blocked.");
  });

  it('no blocked partner (a group DM, a channel, not blocked): no notice while the reader can write', () => {
    expect(composerNotice({ state: 'ok' })).toBeNull();
    expect(composerNotice({ state: 'ok' }, null)).toBeNull();
  });

  it("a channel's own reasons are unchanged", () => {
    expect(composerNotice({ state: 'banned' })).toEqual({ kind: 'banned', text: "You're banned from this community" });
  });
});

describe('dmPartnerId', () => {
  it('is the other member of a 1:1 only', () => {
    expect(dmPartnerId(oneToOne as never, 'me')).toBe('u-troll');
    expect(dmPartnerId(group as never, 'me')).toBeUndefined();
    expect(dmPartnerId(undefined, 'me')).toBeUndefined();
    expect(dmPartnerId(oneToOne as never, undefined)).toBeUndefined();
  });
});

describe('useDmBlockedPartner', () => {
  it('a 1:1 with someone the reader blocked names them', async () => {
    serve({ 'u-troll': true });
    const { result } = renderHook(() => useDmBlockedPartner('dm-1'), { wrapper });
    await waitFor(() => expect(result.current).toEqual({ partnerId: 'u-troll' }));
  });

  it('a 1:1 with nobody blocked is null', async () => {
    const { asked } = serve({});
    const { result } = renderHook(() => useDmBlockedPartner('dm-1'), { wrapper });
    await waitFor(() => expect(asked).toEqual(['u-troll']));
    expect(result.current).toBeNull();
  });

  it('a group DM never asks, even with a blocked member', async () => {
    const { asked } = serve({ 'u-troll': true });
    const { result } = renderHook(() => ({ group: useDmGroup('dm-g').data, blocked: useDmBlockedPartner('dm-g') }), { wrapper });
    await waitFor(() => expect(result.current.group?.id).toBe('dm-g'));
    await act(async () => {});
    expect(result.current.blocked).toBeNull();
    expect(asked).toEqual([]);
  });

  it('a channel (no DM id) is null and asks nothing', async () => {
    const { asked, groups } = serve({ 'u-troll': true });
    const { result } = renderHook(() => useDmBlockedPartner(undefined), { wrapper });
    await act(async () => {});
    expect(groups).toEqual([]);
    expect(result.current).toBeNull();
    expect(asked).toEqual([]);
  });
});
