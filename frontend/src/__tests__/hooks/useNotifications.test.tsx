import { describe, it, expect, vi, beforeEach } from 'vitest';
import React from 'react';
import { renderHook } from '@testing-library/react';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { useNotifications } from '../../hooks/useNotifications';

const mocks = vi.hoisted(() => ({
  getNotificationsOptions: vi.fn((options: unknown) => ({
    queryKey: ['notifications-test', options],
    queryFn: () =>
      Promise.resolve({ notifications: [], total: 0, unreadCount: 0 }),
  })),
}));

vi.mock('../../api-client/@tanstack/react-query.gen', () => ({
  notificationsControllerGetNotificationsOptions:
    mocks.getNotificationsOptions,
  notificationsControllerGetNotificationsQueryKey: () => ['notifications-test'],
  notificationsControllerGetUnreadCountQueryKey: () => ['unread-count-test'],
  notificationsControllerMarkAsReadMutation: () => ({
    mutationFn: () => Promise.resolve(),
  }),
  notificationsControllerMarkAllAsReadMutation: () => ({
    mutationFn: () => Promise.resolve(),
  }),
}));

describe('useNotifications', () => {
  beforeEach(() => {
    mocks.getNotificationsOptions.mockClear();
  });

  it('asks for non-dismissed notifications so the list matches the unread count', () => {
    const queryClient = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    });
    const wrapper = ({ children }: { children: React.ReactNode }) => (
      <QueryClientProvider client={queryClient}>{children}</QueryClientProvider>
    );

    renderHook(() => useNotifications(), { wrapper });

    expect(mocks.getNotificationsOptions).toHaveBeenCalledWith({
      query: { limit: 50, unreadOnly: false, includeDismissed: false },
    });
  });
});
