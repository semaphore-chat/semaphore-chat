/** The windows around a jumped-to message, and older and newer ones, are opened too. */
import { createElement, type ReactNode } from 'react';
import { describe, expect, it, vi } from 'vitest';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { act, renderHook, waitFor } from '@testing-library/react';
import { messagesControllerFindAllForGroup, messagesControllerFindAroundForGroup } from '../../../api-client/sdk.gen';
import { openMessages } from '../../../e2ee/chat/opener';
import { useAnchoredMessages } from '../../../hooks/useAnchoredMessages';
import { createMessage } from '../../test-utils';

vi.mock('../../../api-client/sdk.gen', async (importOriginal) => ({
  ...(await importOriginal<object>()),
  messagesControllerFindAllForGroup: vi.fn(),
  messagesControllerFindAroundForGroup: vi.fn(),
}));
vi.mock('../../../e2ee/chat/opener', async (importOriginal) => ({
  ...(await importOriginal<object>()),
  openMessages: vi.fn(async (_dm: string, rows: { id: string }[]) =>
    rows.map((row) => ({ ...row, id: `opened ${row.id}` })),
  ),
}));

const page = (id: string, more: object) => ({ data: { messages: [createMessage({ id })], ...more } }) as never;

describe('useAnchoredMessages', () => {
  it('opens the window around the message, the older page and the newer one', async () => {
    vi.mocked(messagesControllerFindAroundForGroup).mockResolvedValue(
      page('around', { olderContinuationToken: 'o', newerContinuationToken: 'n' }),
    );
    vi.mocked(messagesControllerFindAllForGroup).mockImplementation(
      async (options) => page((options.query as { direction: string }).direction, {}),
    );
    const client = new QueryClient();
    const { result } = renderHook(() => useAnchoredMessages('dm', 'd', 'm'), {
      wrapper: ({ children }: { children: ReactNode }) => createElement(QueryClientProvider, { client }, children),
    });
    await waitFor(() => expect(result.current.messages).toHaveLength(1));
    await act(() => result.current.onLoadMore());
    await act(() => result.current.onLoadNewer());
    await waitFor(() =>
      expect(result.current.messages.map((m) => m.id)).toEqual(['opened newer', 'opened around', 'opened older']),
    );
    expect(openMessages).toHaveBeenCalledTimes(3);
  });
});
