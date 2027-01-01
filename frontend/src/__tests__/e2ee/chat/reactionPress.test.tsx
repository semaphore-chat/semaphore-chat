/** A press on a reaction in a DM, from the hook: what leaves readable, and what stays on the screen. */
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { act, renderHook } from '@testing-library/react';
import { InfiniteQueryObserver, QueryClient, type InfiniteData } from '@tanstack/react-query';
import { setE2eeNeed } from '../../../e2ee/device/need';
import { clearDmSends, configureDmSend, reactDm } from '../../../data/chat/dmSend';
import { useMessageActions } from '../../../data/chat/useMessageActions';
import { CANT_REACT } from '../../../data/chat/encryptionWords';
import { applyToMessage } from '../../../socket-hub/messageSync';
import { messageQueryKeyForContext } from '../../../utils/messageQueryKeys';
import type { Message } from '../../../types/message.type';
import { createMessage, createTestQueryClient, createTestWrapper } from '../../test-utils';

const h = vi.hoisted(() => ({ snapshot: null as unknown, post: vi.fn(), sealed: vi.fn() }));
vi.mock('../../../api-client/@tanstack/react-query.gen', async (importOriginal) => ({
  ...(await importOriginal<Record<string, unknown>>()),
  messagesControllerAddReactionMutation: () => ({ mutationFn: h.post }),
}));
vi.mock('../../../e2ee/device', async (importOriginal) => ({
  ...(await importOriginal<Record<string, unknown>>()),
  getE2eeSnapshot: () => h.snapshot,
  subscribeE2ee: () => () => {},
  e2eeOpenChat: vi.fn(),
  e2eeReact: h.sealed,
}));
vi.mock('../../../utils/tokenService', async (importOriginal) => ({
  ...(await importOriginal<Record<string, unknown>>()),
  getAccessTokenUserId: () => 'me',
}));

const chat = (over: object = {}) => ({
  phase: 'listed',
  why: null,
  leader: null,
  finishingUnknown: false,
  chats: {
    c: { with: 'them', mode: 'readable', turning: null, finishing: false, checked: true, seen: { encrypted: false, restarts: {} }, ...over },
  },
});
const message = () => createMessage({ id: 'm1', channelId: null, directMessageGroupId: 'c', reactions: [] });

beforeEach(() => {
  clearDmSends();
  setE2eeNeed('engine');
  h.snapshot = chat();
  h.post.mockReset();
  h.sealed.mockReset().mockResolvedValue(null);
  configureDmSend(async () => ({ isGroup: false, other: 'them' }));
});

describe('a readable press the server refuses as encrypted', () => {
  it('leaves readable once, and goes on sealed', async () => {
    h.post.mockRejectedValue({ errorCode: 'CHAT_ENCRYPTED' });
    const hook = renderHook(() => useMessageActions(message(), 'me'), {
      wrapper: createTestWrapper({ queryClient: createTestQueryClient() }),
    });
    await act(async () => void (await hook.result.current.handleReactionClick('+1')));
    expect(h.post).toHaveBeenCalledTimes(1);
    expect(h.sealed).toHaveBeenCalledTimes(1);
  });
});

describe('a refused reaction while an older page is loading', () => {
  it('does not stay on the screen', async () => {
    h.snapshot = chat({ turning: 'on', seen: { encrypted: true, restarts: {} } });
    const queryKey = messageQueryKeyForContext({ directMessageGroupId: 'c' })!;
    const client = new QueryClient();
    const row = message();
    const observer = new InfiniteQueryObserver(client, {
      queryKey,
      initialPageParam: '',
      staleTime: Infinity,
      getNextPageParam: () => 'next',
      queryFn: ({ pageParam, signal }) =>
        pageParam === ''
          ? Promise.resolve({ messages: [row] })
          : new Promise((_, no) => signal.addEventListener('abort', () => no(new Error('aborted')))),
    });
    const stop = observer.subscribe(() => {});
    await vi.waitFor(() => expect(client.getQueryData(queryKey)).toBeTruthy());
    void observer.fetchNextPage();
    await vi.waitFor(() => expect(client.getQueryState(queryKey)!.fetchStatus).toBe('fetching'));
    const writes: Promise<void>[] = [];
    const said = await reactDm({
      message: row,
      emoji: '+1',
      add: true,
      apply: (change) => {
        const written = applyToMessage(client, row, change);
        writes.push(written);
        return written;
      },
      readable: { add: vi.fn(), remove: vi.fn() },
    });
    expect(said).toBe(CANT_REACT);
    await Promise.all(writes);
    const held = client.getQueryData<InfiniteData<{ messages: Message[] }>>(queryKey)!.pages[0].messages[0];
    expect(held.pendingReactions).toBeUndefined();
    stop();
  });
});
