/**
 * `useConversation` reports whether its list shows the newest message: only then is a new one seen, and not
 * counted unread.
 */
import type { ReactNode } from 'react';
import { describe, expect, it, vi } from 'vitest';
import { act, renderHook } from '@testing-library/react';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { createMessage } from '../../test-utils/factories';
import type { Message } from '../../../types/message.type';

const hook = vi.hoisted(() => ({ result: {} as Record<string, unknown> }));
vi.mock('../../../data/chat/useChannelChat', () => ({ useChannelChat: () => ({ messagesHookResult: hook.result }) }));
vi.mock('../../../data/chat/useReadMarks', () => ({
  useReadMarks: () => ({ handleDetachedJumpToPresent: () => undefined, handleVisibleRangeChange: () => undefined, unreadCount: 0, lastReadIndex: -1 }),
}));
vi.mock('../../../hooks/useCurrentUser', () => ({ useCurrentUser: () => ({ user: { id: 'me' } }) }));
vi.mock('../../../hooks/useAutoMarkNotificationsRead', () => ({ useAutoMarkNotificationsRead: () => undefined }));
vi.mock('../../../hooks/useMessageListAnnouncer', () => ({ useMessageListAnnouncer: () => '' }));
vi.mock('../../../hooks/useTypingUsers', () => ({ useTypingUsers: () => [] }));
vi.mock('../../../hooks/useAnchoredModeTransition', () => ({ useAnchoredModeTransition: () => undefined }));

import { useConversation } from '../../../data/chat/useConversation';
import { isNewMessageSeen, isViewedAndFocused, NOTHING_VIEWED, setViewedConversation } from '../../../utils/activeContextTracking';

let minute = 0;
const msg = (id: string) => createMessage({ id, authorId: 'other', sentAt: new Date(Date.UTC(2026, 10, 16, 9, minute++)).toISOString() });
/** The messages hook hands them newest first. */
const newestFirst = (messages: Message[]) => [...messages].reverse();

function result(mode: 'normal' | 'anchored', messages: Message[], extra: Record<string, unknown> = {}) {
  return {
    messages: newestFirst(messages),
    isLoading: false,
    error: null,
    isLoadingMore: false,
    mode,
    jumpToPresent: mode === 'anchored' ? () => undefined : undefined,
    hasNewer: mode === 'anchored',
    isLoadingNewer: false,
    ...(mode === 'normal' ? { isDetachedFromPresent: false, resetToPresent: async () => undefined } : {}),
    ...extra,
  };
}

const wrapper = ({ children }: { children: ReactNode }) => (
  <QueryClientProvider client={new QueryClient()}>{children}</QueryClientProvider>
);

describe('useConversation: a new message counts as seen only at the live bottom (the unread bump)', () => {
  const seen = () => isNewMessageSeen({ channelId: 'ch-1' });

  it('not when the load failed, and then the conversation is not on screen for alerts either', () => {
    vi.spyOn(document, 'hasFocus').mockReturnValue(true);
    setViewedConversation({ ...NOTHING_VIEWED, channelId: 'ch-1' });
    hook.result = result('normal', [], { error: new Error('500') });
    const { rerender, unmount } = renderHook(() => useConversation({ communityId: 'c-1', channelId: 'ch-1' }), { wrapper });
    expect(seen()).toBe(false);
    expect(isViewedAndFocused({ channelId: 'ch-1' })).toBe(false);
    hook.result = result('normal', [msg('a')]);
    rerender();
    expect(seen()).toBe(true);
    unmount();
    setViewedConversation(NOTHING_VIEWED);
    vi.restoreAllMocks();
  });

  it('at the bottom yes; scrolled up, in an older window, detached or gone no', () => {
    vi.spyOn(document, 'hasFocus').mockReturnValue(true);
    setViewedConversation({ ...NOTHING_VIEWED, channelId: 'ch-1' });
    const history = [msg('a'), msg('b')];
    hook.result = result('normal', history);
    const { result: conv, rerender, unmount } = renderHook(() => useConversation({ communityId: 'c-1', channelId: 'ch-1' }), {
      wrapper,
    });
    expect(seen()).toBe(true);
    act(() => conv.current.list.onAtBottomChange(false));
    expect(seen()).toBe(false);
    act(() => conv.current.list.onAtBottomChange(true));
    expect(seen()).toBe(true);

    hook.result = result('anchored', history);
    rerender();
    expect(seen()).toBe(false);
    hook.result = result('normal', history, { isDetachedFromPresent: true });
    rerender();
    expect(seen()).toBe(false);
    hook.result = result('normal', history);
    rerender();
    unmount();
    expect(seen()).toBe(false);
    setViewedConversation(NOTHING_VIEWED);
    vi.restoreAllMocks();
  });
});
