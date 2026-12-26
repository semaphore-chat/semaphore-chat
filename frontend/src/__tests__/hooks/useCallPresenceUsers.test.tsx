/** Presence is read again while in a call: every minute, not in a hidden tab, and as soon as it is shown again. */
import { afterEach, describe, expect, it, vi } from 'vitest';
import { act, renderHook } from '@testing-library/react';
import { focusManager } from '@tanstack/react-query';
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

import { useCallPresenceUsers, type PresenceCall } from '../../hooks/useCallPresenceUsers';

afterEach(() => {
  focusManager.setFocused(undefined);
  vi.useRealTimers();
});

describe('useCallPresenceUsers', () => {
  it.each(['channel', 'dm'] as const)('%s: reads again every minute, and on return to a hidden tab', async (kind) => {
    let reads = 0;
    server.use(
      http.get('http://localhost:3000/api/:group/:id/voice-presence', () => {
        reads += 1;
        return HttpResponse.json({ users: [], count: 0 });
      }),
    );
    vi.useFakeTimers();
    const call: PresenceCall = { kind, id: 'x' };
    renderHook(() => useCallPresenceUsers(call), {
      wrapper: createTestWrapper({ queryClient: createTestQueryClient() }),
    });
    const pass = (ms: number) => act(() => vi.advanceTimersByTimeAsync(ms));
    await pass(100);
    expect(reads).toBe(1);
    await pass(60_000);
    expect(reads).toBe(2);
    act(() => focusManager.setFocused(false));
    await pass(180_000);
    expect(reads).toBe(2);
    act(() => focusManager.setFocused(true));
    await pass(100);
    expect(reads).toBe(3);
  });
});
