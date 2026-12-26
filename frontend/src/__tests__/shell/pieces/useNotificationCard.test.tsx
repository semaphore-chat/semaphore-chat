import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, renderHook } from '@testing-library/react';
import { NOTIFICATION_CARD_KEY, useNotificationCard } from '../../../shell/lounge/pieces/useNotificationCard';

const m = vi.hoisted(() => ({
  installed: true,
  permission: 'default' as NotificationPermission,
  ask: vi.fn(),
  subscribe: vi.fn(),
  supported: true,
  server: true,
}));
vi.mock('../../../hooks/useInstallPrompt', () => ({ useInstallPrompt: () => ({ isInstalled: m.installed }) }));
vi.mock('../../../hooks/usePushNotifications', () => ({
  usePushNotifications: () => ({ isSupported: m.supported, isServerEnabled: m.server, isLoading: false, subscribe: m.subscribe }),
}));
vi.mock('../../../utils/notifications', () => ({
  supportsNotifications: () => true,
  getNotificationPermission: () => m.permission,
  requestNotificationPermission: m.ask,
}));
vi.mock('../../../kit', () => ({ useToasts: () => ({ show: vi.fn() }) }));

beforeEach(() => {
  localStorage.clear();
  m.installed = true;
  m.permission = 'default';
  m.supported = true;
  m.server = true;
  m.subscribe.mockReset().mockResolvedValue(true);
});
afterEach(() => localStorage.clear());

describe('useNotificationCard', () => {
  it('asks nothing until the press, then subscribes and is gone for good', async () => {
    const { result } = renderHook(() => useNotificationCard());
    expect(m.subscribe).not.toHaveBeenCalled();
    await act(async () => result.current!.onEnable());
    expect(m.subscribe).toHaveBeenCalledTimes(1);
    expect(result.current).toBeNull();
    expect(localStorage.getItem(NOTIFICATION_CARD_KEY)).not.toBeNull();
  });

  it('stays closed once closed', () => {
    const first = renderHook(() => useNotificationCard());
    act(() => first.result.current!.onDismiss());
    expect(renderHook(() => useNotificationCard()).result.current).toBeNull();
  });

  it.each([
    ['this device has no push', false, true],
    ['the server has no push', true, false],
  ])('is not shown where %s', (_name, supported, serverHasIt) => {
    m.supported = supported;
    m.server = serverHasIt;
    expect(renderHook(() => useNotificationCard()).result.current).toBeNull();
  });

  it.each([
    ['in a browser tab', false, 'default'],
    ['already allowed', true, 'granted'],
    ['blocked', true, 'denied'],
  ] as const)('is not shown %s', (_name, installed, permission) => {
    m.installed = installed;
    m.permission = permission;
    expect(renderHook(() => useNotificationCard()).result.current).toBeNull();
  });
});
