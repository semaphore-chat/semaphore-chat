/** A failed older page keeps what is loaded. */
import { describe, it, expect, vi, beforeEach } from 'vitest';
import { renderHook, waitFor, act } from '@testing-library/react';
import { QueryClientProvider } from '@tanstack/react-query';
import React from 'react';
import { useJumpToMessage } from '../../hooks/useJumpToMessage';
import { createMessage, createTestQueryClient } from '../test-utils';
import { messagesControllerFindAllForChannel, messagesControllerFindAroundForChannel } from '../../api-client/sdk.gen';

vi.mock('../../api-client/sdk.gen', () => ({
  messagesControllerFindAllForChannel: vi.fn(),
  messagesControllerFindAllForGroup: vi.fn(),
  messagesControllerFindAroundForChannel: vi.fn(),
  messagesControllerFindAroundForGroup: vi.fn(),
}));

const wrapper = () => {
  const queryClient = createTestQueryClient();
  return ({ children }: { children: React.ReactNode }) => (
    <QueryClientProvider client={queryClient}>{children}</QueryClientProvider>
  );
};
const list = vi.mocked(messagesControllerFindAllForChannel);
const around = vi.mocked(messagesControllerFindAroundForChannel);
const latest = { data: { messages: [createMessage({ id: 'latest' })], continuationToken: 'older' } };

describe('useJumpToMessage failures', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    list.mockReset();
    around.mockReset();
  });

  it('a failed older page keeps the messages: no conversation error, and says the page failed', async () => {
    list.mockResolvedValueOnce(latest as never).mockRejectedValue({ statusCode: 500 });
    const { result } = renderHook(() => useJumpToMessage('channel', 'c1', undefined), { wrapper: wrapper() });
    await waitFor(() => expect(result.current.messages).toHaveLength(1));
    await act(() => result.current.onLoadMore());
    await waitFor(() => expect(result.current.olderFailed).toBe(true));
    expect(result.current.error).toBeNull();
    expect(result.current.messages).toHaveLength(1);
  });

  it('a failed older page in a jump stays on the jump', async () => {
    list.mockResolvedValueOnce(latest as never).mockRejectedValue({ statusCode: 500 });
    around.mockResolvedValue({
      data: { messages: [createMessage({ id: 'target' })], olderContinuationToken: 'o' },
    } as never);
    const { result } = renderHook(() => useJumpToMessage('channel', 'c1', 'target'), { wrapper: wrapper() });
    await waitFor(() => expect(result.current.messages.map((m) => m.id)).toEqual(['target']));
    await act(() => result.current.onLoadMore());
    await waitFor(() => expect(result.current.olderFailed).toBe(true));
    expect(result.current.mode).toBe('anchored');
    expect(result.current.error).toBeNull();
  });

});
