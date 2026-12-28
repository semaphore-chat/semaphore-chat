/**
 * The DM screen's wiring for an encrypted chat (#1576), on a fake device: what stands in the composer's place keeps
 * the composer, says itself and takes the focus; a message that waited for "on" is tried once; details belong to
 * one chat.
 */
import { useState } from 'react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { act, screen, waitFor } from '@testing-library/react';
import { http, HttpResponse } from 'msw';
import { KitProvider } from '../../../kit';
import { FileCacheProvider } from '../../../contexts/AvatarCacheContext';
import { UserProfileContext } from '../../../contexts/UserProfileContext';
import { E2eeSourceContext } from '../../../data/e2eeDevices';
import * as words from '../../../data/chat/encryptionWords';
import { NO_SCREEN_CHROME, ScreenChromeContext } from '../../../shell/lounge/screen';
import { DmConversation } from '../../../shell/lounge/screens/DmConversationScreen';
import { EncryptionDetails } from '../../../shell/lounge/pieces/EncryptionDetails';
import { createFakeE2ee, e2eeChatView, e2eeSnapshot, type FakeE2ee } from '../../../stories/fixtures/e2ee';
import { mockViewport, WIDTH } from '../../kit/layout/matchMedia';
import { createMessage, renderWithProviders } from '../../test-utils';
import { server } from '../../msw/server';
import { chatScreenHandlers } from '../../msw/chatScreenHandlers';

vi.mock('../../../api-client/client.gen', async (importOriginal) => {
  const { createClient, createConfig } = await import('../../../api-client/client');
  return {
    ...(await importOriginal<Record<string, unknown>>()),
    client: createClient(createConfig({ baseUrl: 'http://localhost:3000' })),
  };
});

vi.mock('virtua', async () => {
  const ReactMod = await import('react');
  return {
    VList: ReactMod.forwardRef((props: Record<string, unknown>, ref: React.Ref<unknown>) => {
      ReactMod.useImperativeHandle(ref, () => ({ scrollToIndex: () => undefined, findItemIndex: () => 0, scrollSize: 0, viewportSize: 0 }), []);
      return <div>{props.children as React.ReactNode}</div>;
    }),
  };
});

const state = vi.hoisted(() => ({ rows: [] as unknown[], retry: vi.fn(async () => undefined) }));

vi.mock('../../../data/chat/useDmBlockedPartner', () => ({ useDmBlockedPartner: () => null }));
vi.mock('../../../data/chat/useConversation', () => ({
  useConversation: () => ({
    me: 'me',
    orderedMessages: state.rows,
    isLoading: false,
    reachesPresent: true,
    error: null,
    listRef: { current: null },
    list: { mode: 'normal', isLoadingMore: false, unreadCount: 0, lastReadIndex: -1, resetKey: 'c', onAtBottomChange: () => undefined, onVisibleRangeChange: () => undefined },
    jump: { shown: false, newCount: 0, onJump: () => undefined },
    unreadBar: null,
    clearDivider: null,
    typingUserIds: [],
    announcement: '',
  }),
}));
const member = (id: string) => ({ id: `m-${id}`, userId: id, joinedAt: '2026-01-01T00:00:00.000Z', user: { id, username: id, displayName: null, avatarUrl: null, status: null } });
vi.mock('../../../hooks/useDmGroup', () => ({
  useDmGroup: () => ({
    data: { id: 'c', name: null, isGroup: false, createdAt: '2026-01-01T00:00:00.000Z', members: [member('me'), member('anna')], lastMessage: null },
    isPending: false,
    error: null,
  }),
}));
vi.mock('../../../data/dmCall', () => ({
  useDmCall: () => ({ mode: 'idle', people: { people: [], count: 0 }, prompt: null, elsewhere: null, pending: false }),
}));
vi.mock('../../../data/members', () => ({ useBulkPresence: () => ({ data: { presence: {} } }) }));
vi.mock('../../../hooks/useCurrentUser', () => ({ useCurrentUser: () => ({ user: { id: 'me', username: 'me' } }) }));
vi.mock('../../../hooks/useOptimisticSendMessage', async (importOriginal) => ({
  ...(await importOriginal<Record<string, unknown>>()),
  retryOptimisticMessage: (_client: unknown, _send: unknown, message: unknown) => (state.retry as (m: unknown) => unknown)(message),
}));
// A composer with something to hold: what is in it stays while it stays mounted
vi.mock('../../../shell/lounge/screens/chat/ChatComposer', () => ({
  ChatComposer: ({ inputRef }: { inputRef: React.RefObject<HTMLTextAreaElement> }) => {
    const [held, setHeld] = useState('');
    return <textarea aria-label="Message" ref={inputRef} value={held} onChange={(e) => setHeld(e.target.value)} />;
  },
}));

const asked = { user: 'anna', device: 'd', record: { number: 2, hash: 'h' } };
const view = (more: object = {}) => ({ c: e2eeChatView({ with: 'anna', mode: 'encrypted', ...more }) });
const source = (chats = view()) => createFakeE2ee(e2eeSnapshot({ chats }));

function show(fake: FakeE2ee) {
  return renderWithProviders(
    <FileCacheProvider>
      <KitProvider base="#8E75FF" mode="dark" intensity="minimal">
        <E2eeSourceContext.Provider value={fake}>
          <UserProfileContext.Provider value={{ openProfile: () => undefined, closeProfile: () => undefined }}>
            <ScreenChromeContext value={NO_SCREEN_CHROME}>
              <DmConversation params={{ dmGroupId: 'c' }} />
            </ScreenChromeContext>
          </UserProfileContext.Provider>
        </E2eeSourceContext.Provider>
      </KitProvider>
    </FileCacheProvider>,
    { withTheme: false, routerProps: { initialEntries: ['/direct-messages/c'] } },
  );
}

const announced = () =>
  Array.from(document.querySelectorAll('[aria-live], [role="status"], [role="alert"]')).map((node) => node.textContent).join('|');
const unsent = (sendBlocked: object) =>
  createMessage({
    id: 'u1',
    authorId: 'me',
    channelId: null as never,
    directMessageGroupId: 'c',
    sendStatus: 'failed',
    clientNonce: `n-${JSON.stringify(sendBlocked)}`,
    sendBlocked,
  } as never);

beforeEach(() => {
  mockViewport(WIDTH.phone);
  state.rows = [];
  state.retry.mockClear();
  server.use(
    ...chatScreenHandlers,
    http.get('http://localhost:3000/api/read-receipts/dm-peer-reads/:id', () => HttpResponse.json([])),
    http.get('http://localhost:3000/api/auth/sessions', () => HttpResponse.json([])),
  );
});

describe('a box in the composer’s place', () => {
  it('keeps the composer and what is in it, is announced, takes the focus and gives it back', async () => {
    const fake = source();
    const { user } = show(fake);
    const field = await screen.findByRole('textbox', { name: 'Message' });
    await user.type(field, 'half a sentence');
    act(() => fake.set({ chats: view({ mode: 'asked', asked }) }));

    const title = words.offLine('anna');
    await waitFor(() => expect(announced()).toContain(title));
    expect(screen.queryByRole('textbox', { name: 'Message' })).not.toBeInTheDocument();
    expect(field).toBeInTheDocument();
    expect(field.closest('[inert]')).not.toBeNull();
    // On the box itself, where a key being typed presses nothing
    expect(document.activeElement).toHaveAttribute('tabindex', '-1');
    expect(document.activeElement).toHaveTextContent(title);

    await user.click(screen.getByRole('button', { name: words.WRITE_WITHOUT }));
    await waitFor(() => expect(field).toHaveFocus());
    expect(field).toHaveValue('half a sentence');
  });

  it('takes no focus that was elsewhere', async () => {
    const fake = source();
    show(fake);
    await screen.findByRole('textbox', { name: 'Message' });
    act(() => (document.activeElement as HTMLElement | null)?.blur());
    act(() => fake.set({ chats: view({ mode: 'asked', asked }) }));
    expect(document.body).toHaveFocus();
  });
});

describe('unsent messages', () => {
  it('are tried once when encryption comes on, those that waited for it', async () => {
    state.rows = [unsent({ why: 'turning_on' }), unsent({ why: 'no_record' })];
    const fake = source(view({ mode: 'readable', turning: 'on' }));
    show(fake);
    await screen.findByText(words.WAITING_FOR_ON);
    expect(state.retry).not.toHaveBeenCalled();
    act(() => fake.set({ chats: view() }));
    expect(state.retry.mock.calls).toEqual([[state.rows[0]]]);
    act(() => fake.set({ chats: view({ checked: false }) }));
    expect(state.retry).toHaveBeenCalledTimes(1);
  });

  it('are left alone where encryption did not come on', async () => {
    state.rows = [unsent({ why: 'turning_on' })];
    const fake = source(view({ mode: 'readable', turning: 'on' }));
    show(fake);
    await screen.findByText(words.WAITING_FOR_ON);
    act(() => fake.set({ chats: view({ mode: 'readable' }) }));
    expect(state.retry).not.toHaveBeenCalled();
  });

  it('name no device that has no name', async () => {
    state.rows = [unsent({ why: 'removing' })];
    show(source());
    expect(await screen.findByText('Not sent. A device is still being removed.')).toBeInTheDocument();
  });
});

describe('a failure in one chat’s details', () => {
  it('is dismissed for that chat only, when the details go to another', async () => {
    let go: (chat: string) => void = () => {};
    function Details() {
      const [chat, set] = useState('c1');
      go = set;
      return <EncryptionDetails chat={chat} other="anna" me="me" name="Anna" />;
    }
    const fake = createFakeE2ee(
      e2eeSnapshot({
        tells: [
          { id: 1, what: { type: 'could_not_turn_off', chat: 'c1' } },
          { id: 2, what: { type: 'could_not_turn_off', chat: 'c2' } },
        ] as never,
        chats: { c1: e2eeChatView({ mode: 'encrypted' }), c2: e2eeChatView({ mode: 'encrypted' }) },
      }),
    );
    renderWithProviders(
      <KitProvider base="#8E75FF" mode="dark" intensity="minimal">
        <E2eeSourceContext.Provider value={fake}>
          <Details />
        </E2eeSourceContext.Provider>
      </KitProvider>,
      { withTheme: false },
    );
    act(() => go('c2'));
    expect(fake.taps.filter(([name]) => name === 'dismiss')).toEqual([['dismiss', 1]]);
  });
});
