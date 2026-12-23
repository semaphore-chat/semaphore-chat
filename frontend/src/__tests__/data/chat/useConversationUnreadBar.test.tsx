/** `useConversation`'s unread bar: when it is there, where its press goes, and Mark as read. */
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { act, renderHook } from '@testing-library/react';
import { QueryClient } from '@tanstack/react-query';
import { createMessage } from '../../test-utils/factories';
import { createTestWrapper } from '../../test-utils/wrappers';

const hook = vi.hoisted(() => ({
  messages: [] as unknown[],
  marks: {} as Record<string, unknown>,
  jumpToMessage: vi.fn(),
  markRead: vi.fn(() => Promise.resolve(true)),
}));
vi.mock('../../../data/chat/useChannelChat', () => ({
  useChannelChat: () => ({
    jumpToMessage: hook.jumpToMessage,
    messagesHookResult: { messages: hook.messages, isLoading: false, error: null, isLoadingMore: false, mode: 'normal' },
  }),
}));
vi.mock('../../../data/chat/useReadMarks', () => ({ useReadMarks: () => hook.marks }));
vi.mock('../../../utils/markConversationRead', () => ({ markConversationRead: hook.markRead }));
vi.mock('../../../hooks/useCurrentUser', () => ({ useCurrentUser: () => ({ user: { id: 'me' } }) }));
vi.mock('../../../hooks/useAutoMarkNotificationsRead', () => ({ useAutoMarkNotificationsRead: () => undefined }));
vi.mock('../../../hooks/useMessageListAnnouncer', () => ({ useMessageListAnnouncer: () => '' }));
vi.mock('../../../hooks/useTypingUsers', () => ({ useTypingUsers: () => [] }));
vi.mock('../../../hooks/useAnchoredModeTransition', () => ({ useAnchoredModeTransition: () => undefined }));

import { useConversation } from '../../../data/chat/useConversation';

// Newest first, as the messages hook hands them; the list's order is m-0, m-1, m-2.
const messages = [2, 1, 0].map((i) => createMessage({ id: `m-${i}`, sentAt: new Date().toISOString() }));
const clearMarker = vi.fn();

function marks(lastReadIndex: number) {
  return {
    handleDetachedJumpToPresent: () => undefined,
    handleVisibleRangeChange: () => undefined,
    unreadCount: 7,
    lastReadIndex,
    marker: { lastReadMessageId: 'read-1', unreadCount: 7 },
    clearMarker,
  };
}

function render() {
  return renderHook(() => useConversation({ communityId: 'c-1', channelId: 'ch-1' }), {
    wrapper: createTestWrapper({ queryClient: new QueryClient() }),
  });
}

describe('useConversation: the unread bar', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    hook.messages = messages;
    hook.marks = marks(0);
  });

  it('shows once the list says the divider is above, and goes for good once it is on screen', () => {
    const { result } = render();
    expect(result.current.unreadBar).toBeNull();
    act(() => result.current.list.onUnreadDividerPosition?.('above'));
    expect(result.current.unreadBar?.label).toMatch(/^7 new messages since /);
    act(() => result.current.list.onUnreadDividerPosition?.('visible'));
    expect(result.current.unreadBar).toBeNull();
    act(() => result.current.list.onUnreadDividerPosition?.('above'));
    expect(result.current.unreadBar).toBeNull();
  });

  it('scrolls to a loaded first unread message', () => {
    const { result } = render();
    const scrollToMessage = vi.fn();
    result.current.listRef.current = { scrollToMessage, scrollToBottom: () => undefined };
    act(() => result.current.list.onUnreadDividerPosition?.('above'));
    act(() => result.current.unreadBar?.onJump());
    expect(scrollToMessage).toHaveBeenCalledWith('m-1');
    expect(hook.jumpToMessage).not.toHaveBeenCalled();
  });

  it('jumps around the last read message when it is not loaded, and says no time', () => {
    hook.marks = marks(-1);
    const { result } = render();
    expect(result.current.unreadBar?.label).toBe('7 new messages');
    act(() => result.current.unreadBar?.onJump());
    expect(hook.jumpToMessage).toHaveBeenCalledWith('read-1');
  });

  it('Mark as read drops the held divider and reads the conversation', async () => {
    hook.marks = marks(-1);
    const { result } = render();
    await act(async () => {
      await result.current.unreadBar?.onMarkRead();
    });
    expect(clearMarker).toHaveBeenCalled();
    expect(hook.markRead).toHaveBeenCalledWith(expect.anything(), 'channel', 'ch-1');
  });
});
