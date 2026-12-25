import { describe, expect, it, vi } from 'vitest';
import { renderHook, waitFor } from '@testing-library/react';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { createElement, type ReactNode } from 'react';
import { http, HttpResponse } from 'msw';
import { useMemberModeration } from '../../data/memberModeration';
import { server } from '../msw/server';

vi.mock('../../api-client/client.gen', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../../api-client/client.gen')>();
  const { createClient, createConfig } = await import('../../api-client/client');
  return { ...actual, client: createClient(createConfig({ baseUrl: 'http://localhost:3000' })) };
});
vi.mock('../../hooks/useCurrentUser', () => ({ useCurrentUser: () => ({ user: { id: 'me', role: 'OWNER' } }) }));

const BASE = 'http://localhost:3000/api';

describe('useMemberModeration: Remove timeout', () => {
  it.each([
    ['the server says no', { canLift: false }, false],
    ['the server says yes', { canLift: true }, true],
    ['the server says nothing about lifting', {}, true],
  ])('%s', async (_name, extra, offered) => {
    server.use(
      http.get(`${BASE}/membership/community/:communityId/user/:userId`, () => HttpResponse.json({ roles: [] })),
      http.get(`${BASE}/users/:id`, () => HttpResponse.json({ id: 'bob', role: 'USER' })),
      http.get(`${BASE}/moderation/timeout-status/:communityId/:userId`, () =>
        HttpResponse.json({ isTimedOut: true, ...extra }),
      ),
    );
    const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
    const wrapper = ({ children }: { children: ReactNode }) => createElement(QueryClientProvider, { client }, children);
    const { result } = renderHook(() => useMemberModeration('c-1', 'bob', true), { wrapper });
    await waitFor(() => expect(result.current.status).toBe('ready'));
    expect(result.current.timedOut).toBe(true);
    expect(result.current.options.removeTimeout).toBe(offered);
  });
});
