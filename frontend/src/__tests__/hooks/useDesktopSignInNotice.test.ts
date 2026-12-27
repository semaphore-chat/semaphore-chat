import { describe, it, expect, vi, beforeEach } from 'vitest';
import { act, renderHook } from '@testing-library/react';
import { ServerEvents } from '@semaphore-chat/shared';
import { useDesktopSignInNotice } from '../../hooks/useDesktopSignInNotice';
import { dismissDesktopSignInNotice, readDesktopSignInNotice, useDesktopSignInBanner } from '../../data/signInNotice';

let handler: ((payload: unknown) => void) | undefined;
let subscribedTo: string | undefined;

vi.mock('../../socket-hub/useServerEvent', () => ({
  useServerEvent: (event: string, callback: (payload: unknown) => void) => {
    subscribedTo = event;
    handler = callback;
  },
}));

describe('useDesktopSignInNotice', () => {
  beforeEach(() => dismissDesktopSignInNotice());

  it('raises the notice when another device signs in', () => {
    renderHook(() => useDesktopSignInNotice());

    expect(subscribedTo).toBe(ServerEvents.DESKTOP_SIGN_IN);
    expect(readDesktopSignInNotice()).toBe(false);
    handler?.({ ipAddress: '203.0.113.9', signedInAt: '2026-11-05T00:00:00.000Z' });

    expect(readDesktopSignInNotice()).toBe(true);
  });

  it('passes on that a provider was connected', () => {
    renderHook(() => useDesktopSignInNotice());
    const { result } = renderHook(() => useDesktopSignInBanner());

    act(() => handler?.({ ipAddress: null, signedInAt: '2026-11-05T00:00:00.000Z', kind: 'link' }));

    expect(result.current?.message).toContain('A sign-in provider was connected');
  });
});
