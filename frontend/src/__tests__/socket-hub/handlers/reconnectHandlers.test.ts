import { describe, it, expect, beforeEach, onTestFinished, vi, type MockInstance } from 'vitest';
import { QueryClient } from '@tanstack/react-query';
import { notificationsControllerGetChannelOverridesQueryKey } from '../../../api-client/@tanstack/react-query.gen';
import { handleReconnect, markReconnectGap } from '../../../socket-hub/handlers/reconnectHandlers';
import { RECONNECT_LISTS_DELAY_MS } from '../../../socket-hub/handlers/listsRefetch';
import { createInfiniteData, createMessage } from '../../test-utils';
import { channelMessagesQueryKey, dmMessagesQueryKey } from '../../../utils/messageQueryKeys';

describe('handleReconnect', () => {
  let queryClient: QueryClient;
  let invalidateSpy: MockInstance<QueryClient['invalidateQueries']>;
  let resetSpy: MockInstance<QueryClient['resetQueries']>;

  beforeEach(() => {
    queryClient = new QueryClient();
    invalidateSpy = vi.spyOn(queryClient, 'invalidateQueries');
    resetSpy = vi.spyOn(queryClient, 'resetQueries');
  });

  it('invalidates channel messages that are still at the live edge', () => {
    const live = createInfiniteData([createMessage()]);
    queryClient.setQueryData(channelMessagesQueryKey('chan-1'), live);

    handleReconnect(queryClient);

    expect(invalidateSpy).toHaveBeenCalledWith({
      queryKey: channelMessagesQueryKey('chan-1'),
      exact: true,
      refetchType: 'none',
    });
  });

  it('invalidates DM messages that are still at the live edge', () => {
    const live = createInfiniteData([createMessage()]);
    queryClient.setQueryData(dmMessagesQueryKey('dm-1'), live);

    handleReconnect(queryClient);

    expect(invalidateSpy).toHaveBeenCalledWith({
      queryKey: dmMessagesQueryKey('dm-1'),
      exact: true,
      refetchType: 'none',
    });
  });

  it('resets detached message queries instead of invalidating them', () => {
    const detached = { ...createInfiniteData([createMessage()]), pageParams: ['cursor-uuid'] };
    queryClient.setQueryData(channelMessagesQueryKey('chan-detached'), detached);
    const live = createInfiniteData([createMessage()]);
    queryClient.setQueryData(channelMessagesQueryKey('chan-live'), live);

    markReconnectGap(queryClient, true);
    handleReconnect(queryClient);

    expect(resetSpy).toHaveBeenCalledWith({ queryKey: channelMessagesQueryKey('chan-detached'), exact: true });
    // live window: not reset (still handled by invalidation)
    expect(resetSpy).not.toHaveBeenCalledWith({ queryKey: channelMessagesQueryKey('chan-live'), exact: true });
    expect(queryClient.getQueryState(channelMessagesQueryKey('chan-live'))?.isInvalidated).toBe(true);
  });

  it('invalidates the list of channel notification overrides', () => {
    handleReconnect(queryClient);

    expect(invalidateSpy).toHaveBeenCalledWith({ queryKey: notificationsControllerGetChannelOverridesQueryKey() });
  });

  it('invalidates one channel\'s override and the notification settings', () => {
    handleReconnect(queryClient);

    for (const _id of ['notificationsControllerGetChannelOverride', 'notificationsControllerGetSettings']) {
      expect(invalidateSpy).toHaveBeenCalledWith({ queryKey: [{ _id }] });
    }
  });

  it('invalidates read receipts', () => {
    handleReconnect(queryClient);

    const calls = invalidateSpy.mock.calls.map((c) => c[0]);
    const hasReadReceipts = calls.some((call) => {
      const key = (call as { queryKey: unknown[] }).queryKey;
      return JSON.stringify(key).includes('readReceiptsControllerGetUnreadCounts');
    });
    expect(hasReadReceipts).toBe(true);
  });

  it('invalidates DM peer reads queries', () => {
    handleReconnect(queryClient);

    expect(invalidateSpy).toHaveBeenCalledWith(
      expect.objectContaining({
        queryKey: [{ _id: 'readReceiptsControllerGetDmPeerReads' }],
      }),
    );
  });

  it('invalidates notification unread count', () => {
    handleReconnect(queryClient);

    const calls = invalidateSpy.mock.calls.map((c) => c[0]);
    const hasNotifCount = calls.some((call) => {
      const key = (call as { queryKey: unknown[] }).queryKey;
      return JSON.stringify(key).includes('notificationsControllerGetUnreadCount');
    });
    expect(hasNotifCount).toBe(true);
  });

  it('invalidates notification list', () => {
    handleReconnect(queryClient);

    const calls = invalidateSpy.mock.calls.map((c) => c[0]);
    const hasNotifList = calls.some((call) => {
      const key = (call as { queryKey: unknown[] }).queryKey;
      return JSON.stringify(key).includes('notificationsControllerGetNotifications');
    });
    expect(hasNotifList).toBe(true);
  });

  it('invalidates channel voice presence', () => {
    handleReconnect(queryClient);

    expect(invalidateSpy).toHaveBeenCalledWith(
      expect.objectContaining({
        queryKey: [{ _id: 'voicePresenceControllerGetChannelPresence' }],
      }),
    );
  });

  it('invalidates DM voice presence', () => {
    handleReconnect(queryClient);

    expect(invalidateSpy).toHaveBeenCalledWith(
      expect.objectContaining({
        queryKey: [{ _id: 'dmVoicePresenceControllerGetDmPresence' }],
      }),
    );
  });
});

describe('handleReconnect and friend requests', () => {
  it('refetches the pending requests, which the badge and the request alerts read', () => {
    vi.useFakeTimers();
    onTestFinished(() => void vi.useRealTimers());
    const queryClient = new QueryClient();
    queryClient.setQueryData([{ _id: 'friendsControllerGetPendingRequests' }], { sent: [], received: [] });

    handleReconnect(queryClient);
    vi.advanceTimersByTime(RECONNECT_LISTS_DELAY_MS);

    expect(queryClient.getQueryState([{ _id: 'friendsControllerGetPendingRequests' }])?.isInvalidated).toBe(true);
  });
});
