/**
 * The conversation screen (C4 I2b), on faked conversations and groups: its states, the header for a 1:1 and a group,
 * the composer's DM target, Back to the inbox, and a switch from one conversation to another (nothing of the first,
 * its typing line above all, shows in the second). The right island's two shapes are here too. The chat's behaviour
 * is the shared layer's (its hooks have their own tests); this checks the screen's wiring.
 */
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { http, HttpResponse } from 'msw';
import { server } from '../../msw/server';
import type { QueryClient } from '@tanstack/react-query';
import { handleReadReceiptUpdated } from '../../../socket-hub/handlers/messageHandlers';
import { useLocation, useNavigate } from 'react-router-dom';
import { KitProvider } from '../../../kit';
import { FileCacheProvider } from '../../../contexts/AvatarCacheContext';
import { UserProfileContext } from '../../../contexts/UserProfileContext';
import { NO_SCREEN_CHROME, ScreenChromeContext } from '../../../shell/lounge/screen';
import { DmConversation } from '../../../shell/lounge/screens/DmConversationScreen';
import { DmMembersIsland } from '../../../shell/lounge/pieces/DmMembersIsland';
import { forgetRouteMemory, notePathname } from '../../../shell/routeMemory';
import { mockViewport, WIDTH } from '../../kit/layout/matchMedia';
import { createMessage, createTestQueryClient, renderWithProviders } from '../../test-utils';
import { SpanType } from '../../../types/message.type';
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
      return (
        <div role={props.role as string} aria-label={props['aria-label'] as string}>
          {props.children as React.ReactNode}
        </div>
      );
    }),
  };
});

const state = vi.hoisted(() => ({
  conversations: {} as Record<string, unknown>,
  groups: {} as Record<string, unknown>,
  groupPending: new Set<string>(),
  groupErrors: {} as Record<string, unknown>,
  presence: {} as Record<string, boolean>,
  conversationCalls: [] as string[],
  blocked: new Set<string>(),
}));

vi.mock('../../../data/chat/useDmBlockedPartner', () => ({
  useDmBlockedPartner: (id: string | undefined) => (id !== undefined && state.blocked.has(id) ? { partnerId: 'u-aiko' } : null),
}));

vi.mock('../../../data/chat/useConversation', () => ({
  useConversation: ({ target }: { target: { dmGroupId: string } }) => {
    state.conversationCalls.push(target.dmGroupId);
    return state.conversations[target.dmGroupId];
  },
}));

vi.mock('../../../hooks/useDmGroup', () => ({
  useDmGroup: (id: string | undefined) => {
    if (id === undefined || state.groupPending.has(id)) return { data: undefined, isPending: true, error: null };
    if (state.groupErrors[id] !== undefined) return { data: state.groups[id], isPending: false, error: state.groupErrors[id] };
    return { data: state.groups[id], isPending: false, error: null };
  },
}));

const dmCall = vi.hoisted(() => ({
  start: vi.fn(),
  join: vi.fn(),
  current: null as unknown,
}));
vi.mock('../../../data/dmCall', () => ({ useDmCall: () => dmCall.current }));

// The inline call is its own piece (DmInlineCall's test): here a stand-in with its size and its size buttons.
vi.mock('../../../shell/lounge/screens/room/DmInlineCall', () => ({
  DmInlineCall: (props: { size: string; joining: boolean; name: string; onSize(size: string): void }) => (
    <div data-testid="dm-inline-call" data-size={props.size} data-joining={String(props.joining)} data-name={props.name}>
      <button type="button" onClick={() => props.onSize(props.size === 'full' ? 'split' : 'full')}>
        Toggle full size
      </button>
      <button type="button" onClick={() => props.onSize('hidden')}>
        Hide the call
      </button>
    </div>
  ),
}));

vi.mock('../../../data/members', () => ({
  useBulkPresence: () => ({ data: { presence: state.presence } }),
}));

vi.mock('../../../hooks/useCurrentUser', () => ({
  useCurrentUser: () => ({ user: { id: 'me', username: 'me', displayName: null } }),
}));

vi.mock('../../../hooks/useUser', () => ({
  useUsers: (ids: string[]) => ids.map((id) => ({ data: { id, username: id, displayName: null } })),
}));

const openProfile = vi.hoisted(() => vi.fn());

vi.mock('../../../shell/lounge/screens/chat/ChatComposer', () => ({
  ChatComposer: ({ target, me }: { target: { kind: string; dmGroupId: string }; me: string }) => (
    <div data-testid="dm-composer" data-target={`${target.kind}/${target.dmGroupId}`} data-me={me} />
  ),
}));

function makeConversation(overrides: Record<string, unknown> = {}) {
  return {
    me: 'me',
    orderedMessages: [],
    isLoading: false,
    reachesPresent: true,
    error: null,
    listRef: { current: null },
    list: {
      mode: 'normal',
      isLoadingMore: false,
      unreadCount: 0,
      lastReadIndex: -1,
      resetKey: 'dm-a',
      onAtBottomChange: () => undefined,
      onVisibleRangeChange: () => undefined,
    },
    jump: { shown: false, newCount: 0, onJump: () => undefined },
    unreadBar: null,
    clearDivider: null,
    typingUserIds: [],
    announcement: '',
    ...overrides,
  };
}

const member = (id: string, username: string, displayName: string | null = null) => ({
  id: `m-${id}`,
  userId: id,
  joinedAt: '2026-01-01T00:00:00.000Z',
  user: { id, username, displayName, avatarUrl: null, status: null },
});

const me = member('me', 'me');
const aiko = member('u-aiko', 'aiko', 'Aiko');
const dropbear = member('u-dropbear', 'dropbear');

const oneToOne = (id = 'dm-a') => ({
  id,
  name: null,
  isGroup: false,
  createdAt: '2026-01-01T00:00:00.000Z',
  members: [me, aiko],
  lastMessage: null,
});

const group = (id = 'dm-g') => ({
  id,
  name: null,
  isGroup: true,
  createdAt: '2026-01-01T00:00:00.000Z',
  members: [me, aiko, dropbear],
  lastMessage: null,
});

function dmMessage(id: string, text: string) {
  return createMessage({
    id,
    channelId: null as never,
    directMessageGroupId: 'dm-a',
    authorId: 'u-aiko',
    spans: [{ type: SpanType.PLAINTEXT, text }],
  });
}

function Where() {
  const location = useLocation();
  return <output data-testid="where">{location.pathname + location.search}</output>;
}

/** The call bar's Open call view: the same conversation's path, carrying the state that shows the call. */
function OpenCallView() {
  const navigate = useNavigate();
  return (
    <button type="button" onClick={() => navigate('/direct-messages/dm-a', { state: { showCall: true } })}>
      Open call view
    </button>
  );
}

function ui(dmGroupId = 'dm-a') {
  return (
    <FileCacheProvider>
      <KitProvider base="#8E75FF" mode="dark" intensity="minimal">
        <UserProfileContext.Provider value={{ openProfile, closeProfile: () => undefined }}>
          <ScreenChromeContext value={NO_SCREEN_CHROME}>
            <DmConversation params={{ dmGroupId }} />
            <Where />
            <OpenCallView />
          </ScreenChromeContext>
        </UserProfileContext.Provider>
      </KitProvider>
    </FileCacheProvider>
  );
}

function setup(entries = ['/direct-messages/dm-a'], dmGroupId = 'dm-a') {
  const queryClient = createTestQueryClient();
  const view = renderWithProviders(ui(dmGroupId), {
    queryClient,
    routerProps: { initialEntries: entries, initialIndex: entries.length - 1 },
  });
  return { ...view, show: (id: string) => view.rerender(ui(id)) };
}

/** The conversation's call, as `useDmCall` would report it, with this test's overrides. */
function setCall(overrides: Record<string, unknown> = {}): void {
  dmCall.current = {
    mode: 'idle',
    people: { people: [], count: 0 },
    prompt: null,
    start: dmCall.start,
    join: dmCall.join,
    elsewhere: null,
    pending: false,
    ...overrides,
  };
}

beforeEach(() => {
  mockViewport(WIDTH.phone);
  forgetRouteMemory();
  state.conversationCalls.length = 0;
  state.groupPending.clear();
  state.blocked.clear();
  state.groupErrors = {};
  state.presence = { 'u-aiko': true };
  openProfile.mockClear();
  dmCall.start.mockReset().mockResolvedValue('joined');
  dmCall.join.mockReset().mockResolvedValue('joined');
  setCall();
  state.groups = { 'dm-a': oneToOne(), 'dm-b': oneToOne('dm-b'), 'dm-g': group() };
  state.conversations = {
    'dm-a': makeConversation({ orderedMessages: [dmMessage('m-1', 'are you coming friday?')] }),
    'dm-b': makeConversation({ orderedMessages: [dmMessage('m-2', 'the other conversation')] }),
    'dm-g': makeConversation(),
  };
});

beforeEach(() => server.use(...chatScreenHandlers));

describe('DmConversation', () => {
  describe('Seen by', () => {
    const mine = (id: string, minute: number) =>
      createMessage({
        id,
        channelId: null as never,
        directMessageGroupId: 'dm-a',
        authorId: 'me',
        sentAt: `2026-01-01T12:0${minute}:00.000Z`,
        spans: [{ type: SpanType.PLAINTEXT, text: id }],
      });
    const reads = (...userIds: string[]) =>
      server.use(
        http.get('http://localhost:3000/api/read-receipts/dm-peer-reads/:id', () =>
          HttpResponse.json(userIds.map((userId) => ({ userId, lastReadAt: '2026-01-01T12:05:00.000Z' }))),
        ),
      );

    it('goes under your newest message only, and names the reader in a 1:1 as plain text', async () => {
      reads('u-aiko');
      state.conversations['dm-a'] = makeConversation({
        orderedMessages: [mine('first', 1), mine('second', 2), dmMessage('theirs', 'ok')],
      });
      setup();
      const line = await screen.findByText('Seen by Aiko');
      expect(screen.getAllByText(/Seen by/)).toHaveLength(1);
      expect(line.closest('[role="article"]')).toHaveTextContent('second');
      expect(line.closest('button')).toBeNull();
    });

    it('a group’s line lists everyone on a press', async () => {
      reads('u-aiko', 'u-dropbear');
      state.conversations['dm-g'] = makeConversation({ orderedMessages: [mine('hello', 1)] });
      const { user } = setup(['/direct-messages/dm-g'], 'dm-g');
      await user.click(await screen.findByRole('button', { name: 'Seen by Aiko, dropbear' }));
      const sheet = await screen.findByRole('dialog', { name: 'Seen by 2' });
      expect(within(sheet).getByText('dropbear')).toBeInTheDocument();
    });

    const readEvent = (queryClient: QueryClient, userId: string, lastReadAt: string, dmGroupId = 'dm-g') =>
      act(() =>
        handleReadReceiptUpdated(
          { channelId: null, directMessageGroupId: dmGroupId, lastReadMessageId: 'x', lastReadAt, userId, username: userId, displayName: null, avatarUrl: null },
          queryClient,
        ),
      );

    it('a live read event updates the line', async () => {
      reads('u-aiko');
      state.conversations['dm-g'] = makeConversation({ orderedMessages: [mine('hello', 1)] });
      const { queryClient } = setup(['/direct-messages/dm-g'], 'dm-g');
      await screen.findByText('Seen by Aiko');
      readEvent(queryClient, 'u-dropbear', '2026-01-01T12:06:00.000Z');
      expect(await screen.findByText('Seen by Aiko, dropbear')).toBeInTheDocument();
    });

    it('a sheet whose message stops being your newest closes and stays closed', async () => {
      reads('u-aiko', 'u-dropbear');
      state.conversations['dm-g'] = makeConversation({ orderedMessages: [mine('hello', 1)] });
      const { user, queryClient, show } = setup(['/direct-messages/dm-g'], 'dm-g');
      await user.click(await screen.findByRole('button', { name: 'Seen by Aiko, dropbear' }));
      await screen.findByRole('dialog', { name: 'Seen by 2' });
      state.conversations['dm-g'] = makeConversation({ orderedMessages: [mine('hello', 1), mine('from my phone', 7)] });
      show('dm-g');
      await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
      readEvent(queryClient, 'u-aiko', '2026-01-01T12:08:00.000Z');
      readEvent(queryClient, 'u-dropbear', '2026-01-01T12:09:00.000Z');
      await screen.findByRole('button', { name: 'Seen by Aiko, dropbear' });
      expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    });

    it('is absent while the loaded window does not reach the present', async () => {
      reads('u-aiko');
      state.conversations['dm-a'] = makeConversation({ orderedMessages: [mine('old', 1)], reachesPresent: false });
      const { queryClient } = setup();
      await screen.findByText('old');
      await waitFor(() => expect(queryClient.isFetching()).toBe(0));
      expect(screen.queryByText(/Seen by/)).not.toBeInTheDocument();
    });

    it('skips a newest message that is pending, failed or deleted', async () => {
      reads('u-aiko');
      state.conversations['dm-a'] = makeConversation({
        orderedMessages: [
          mine('sent', 1),
          { ...mine('pending', 2), sendStatus: 'pending' as const },
          { ...mine('failed', 3), sendStatus: 'failed' as const },
          { ...mine('deleted', 4), deletedAt: '2026-01-01T12:04:30.000Z' },
        ],
      });
      setup();
      const line = await screen.findByText('Seen by Aiko');
      expect(line.closest('[role="article"]')).toHaveTextContent('sent');
    });

    it('is absent while nobody has read it', async () => {
      reads();
      state.conversations['dm-a'] = makeConversation({ orderedMessages: [mine('hello', 1)] });
      setup();
      await screen.findByText('hello');
      expect(screen.queryByText(/Seen by/)).not.toBeInTheDocument();
    });
  });

  it('is one conversation per group: a 1:1 header has the other person, their presence and the chat', () => {
    setup();
    expect(screen.getByRole('heading', { level: 1, name: 'Aiko' })).toBeInTheDocument();
    expect(screen.getByText('Online')).toBeInTheDocument();
    expect(screen.getByText('are you coming friday?')).toBeInTheDocument();
    expect(screen.getByTestId('dm-composer')).toHaveAttribute('data-target', 'dm/dm-a');
    expect(screen.getByTestId('dm-composer')).toHaveAttribute('data-me', 'me');
  });

  it('a group header is its compact name and its member count', () => {
    setup(['/direct-messages/dm-g'], 'dm-g');
    expect(screen.getByRole('heading', { level: 1, name: 'Aiko, dropbear' })).toBeInTheDocument();
    expect(screen.getByText('3 members')).toBeInTheDocument();
  });

  it('the header starts a voice and a video call, and reads Join while someone is in it', async () => {
    const { user, show } = setup();
    await user.click(screen.getByRole('button', { name: 'Start call' }));
    expect(dmCall.start).toHaveBeenCalledWith({ video: false });
    await user.click(screen.getByRole('button', { name: 'Start video call' }));
    expect(dmCall.start).toHaveBeenCalledWith({ video: true });

    setCall({ mode: 'available' });
    show('dm-a');
    // The header's and the prompt's: both join the same call.
    expect(screen.getAllByRole('button', { name: 'Join call' })).toHaveLength(2);
    expect(screen.getByRole('button', { name: 'Join with video' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Start call' })).toBeNull();
    expect(screen.queryByRole('button', { name: 'Start video call' })).toBeNull();
  });

  it('a 1:1 with someone the reader blocked offers no call to start (#1259)', () => {
    state.blocked.add('dm-a');
    setup();
    expect(screen.getByRole('button', { name: 'Start call' })).toBeDisabled();
    expect(screen.getByRole('button', { name: 'Start video call' })).toBeDisabled();
  });

  it('the header offers no call to start while the group is loading', () => {
    state.groupPending.add('dm-a');
    setup();
    expect(screen.getByRole('button', { name: 'Start call' })).toBeDisabled();
    expect(screen.getByRole('button', { name: 'Start video call' })).toBeDisabled();
  });

  it('a conversation that is gone has no call controls', () => {
    delete state.groups['dm-a'];
    state.groupErrors['dm-a'] = { status: 404 };
    setup();
    expect(screen.queryByRole('button', { name: 'Start call' })).toBeNull();
    expect(screen.queryByRole('button', { name: 'Start video call' })).toBeNull();
  });

  it('the header is disabled while the call is rejoining', () => {
    setCall({ mode: 'rejoining' });
    setup();
    expect(screen.getByRole('button', { name: 'Start call' })).toBeDisabled();
    expect(screen.getByRole('button', { name: 'Start video call' })).toBeDisabled();
    expect(screen.queryByTestId('dm-inline-call')).toBeNull();
  });

  it.each([
    ['joining', { mode: 'joining' }, false],
    ['in the call', { mode: 'inCall' }, false],
    ['a join pressed here', { pending: true }, true],
  ])('%s: the call is inline, and the header call buttons make way for its controls', (_name, call, joining) => {
    setCall(call);
    setup();
    const inline = screen.getByTestId('dm-inline-call');
    expect(inline).toHaveAttribute('data-joining', String(joining));
    expect(inline).toHaveAttribute('data-name', 'Aiko');
    expect(screen.queryByRole('button', { name: 'Start call' })).toBeNull();
    expect(screen.queryByRole('button', { name: 'Start video call' })).toBeNull();
    // No prompt while the call is here.
    expect(screen.queryByRole('button', { name: 'Join call' })).toBeNull();
  });

  it('on a phone the call opens full size; hidden, the header offers Show the call, which brings it back', async () => {
    setCall({ mode: 'inCall' });
    const { user } = setup();
    expect(screen.getByTestId('dm-inline-call')).toHaveAttribute('data-size', 'full');
    await user.click(screen.getByRole('button', { name: 'Hide the call' }));
    expect(screen.getByTestId('dm-inline-call')).toHaveAttribute('data-size', 'hidden');
    await user.click(screen.getByRole('button', { name: 'Show the call' }));
    expect(screen.getByTestId('dm-inline-call')).toHaveAttribute('data-size', 'full');
    expect(screen.queryByRole('button', { name: 'Show the call' })).toBeNull();
  });

  it.each([
    ['a phone', WIDTH.phone, 'full'],
    ['wide', WIDTH.wide, 'split'],
  ])('Open call view on the bar shows a hidden call again on %s: %s', async (_name, width, size) => {
    mockViewport(width);
    setCall({ mode: 'inCall' });
    const { user } = setup();
    await user.click(screen.getByRole('button', { name: 'Hide the call' }));
    expect(screen.getByTestId('dm-inline-call')).toHaveAttribute('data-size', 'hidden');
    // The same path, with the state Open call view carries: nothing remounts, and the call comes back.
    await user.click(screen.getByRole('button', { name: 'Open call view' }));
    expect(screen.getByTestId('dm-inline-call')).toHaveAttribute('data-size', size);
    expect(screen.queryByRole('button', { name: 'Show the call' })).toBeNull();
  });

  it('at wide the call opens split with the chat, at the saved ratio; a resize is saved under the old key', async () => {
    mockViewport(WIDTH.wide);
    localStorage.setItem('semaphore_dm_stage_ratio', JSON.stringify(0.6));
    setCall({ mode: 'inCall' });
    setup();
    expect(screen.getByTestId('dm-inline-call')).toHaveAttribute('data-size', 'split');
    const separator = screen.getByRole('separator', { name: 'Resize the call' });
    expect(separator).toHaveAttribute('aria-valuenow', '60');
    fireEvent.keyDown(separator, { key: 'End' });
    expect(JSON.parse(localStorage.getItem('semaphore_dm_stage_ratio') ?? 'null')).toBe(0.75);
    localStorage.removeItem('semaphore_dm_stage_ratio');
  });

  it('a call that ends takes its size with it: the next one opens at the default', async () => {
    mockViewport(WIDTH.wide);
    setCall({ mode: 'inCall' });
    const { user, show } = setup();
    await user.click(screen.getByRole('button', { name: 'Toggle full size' }));
    expect(screen.getByTestId('dm-inline-call')).toHaveAttribute('data-size', 'full');
    setCall();
    show('dm-a');
    expect(screen.queryByTestId('dm-inline-call')).toBeNull();
    setCall({ mode: 'inCall' });
    show('dm-a');
    expect(screen.getByTestId('dm-inline-call')).toHaveAttribute('data-size', 'split');
  });

  const unreadConversation = () => {
    const onMarkRead = vi.fn(() => Promise.resolve(true));
    const clearDivider = vi.fn();
    state.conversations['dm-a'] = makeConversation({
      orderedMessages: [dmMessage('m-1', 'are you coming friday?')],
      unreadBar: { label: '2 new messages', onJump: () => undefined, onMarkRead },
      clearDivider,
    });
    return { onMarkRead, clearDivider };
  };

  it('Escape marks the unread bar read in a DM', async () => {
    const { onMarkRead } = unreadConversation();
    const { user } = setup();
    await user.keyboard('{Escape}');
    expect(onMarkRead).toHaveBeenCalledTimes(1);
  });

  it('Escape leaves the unread bar alone while the call fills the pane', async () => {
    const { onMarkRead, clearDivider } = unreadConversation();
    setCall({ mode: 'inCall' });
    const { user } = setup();
    expect(screen.getByTestId('dm-inline-call')).toHaveAttribute('data-size', 'full');
    await user.keyboard('{Escape}');
    expect(onMarkRead).not.toHaveBeenCalled();
    expect(clearDivider).not.toHaveBeenCalled();
  });

  it('a failed start says so in a danger toast', async () => {
    dmCall.start.mockResolvedValue('failed');
    const { user } = setup();
    await user.click(screen.getByRole('button', { name: 'Start call' }));
    expect(await screen.findByText("Couldn't join the call. Try again.")).toBeInTheDocument();
  });

  it('available: the prompt names who is in the call and its Join joins it', async () => {
    setCall({
      mode: 'available',
      people: {
        people: [
          { id: 'u-aiko', name: 'Aiko', avatarFileId: null, deafened: false, serverMuted: false },
          { id: 'u-dropbear', name: 'dropbear', avatarFileId: null, deafened: false, serverMuted: false },
        ],
        count: 2,
      },
    });
    const { user } = setup();
    expect(screen.getByText('2 in the call')).toBeInTheDocument();
    expect(screen.getByText('Aiko, dropbear')).toBeInTheDocument();
    await user.click(screen.getAllByRole('button', { name: 'Join call' })[1]);
    expect(dmCall.join).toHaveBeenCalledTimes(1);
  });

  it('ringing: the prompt names the caller; Join accepts and Decline declines', async () => {
    const accept = vi.fn().mockResolvedValue('joined');
    const decline = vi.fn();
    setCall({
      mode: 'ringing',
      prompt: { dmGroupId: 'dm-a', callerName: 'Aiko', groupName: 'Aiko', accept, decline },
    });
    const { user } = setup();
    expect(screen.getByText('Aiko is calling…')).toBeInTheDocument();
    // The header's Join and the prompt's: the prompt's answers the ring.
    expect(screen.getByRole('button', { name: 'Join with video' })).toBeInTheDocument();
    const joins = screen.getAllByRole('button', { name: 'Join call' });
    await user.click(joins[joins.length - 1]);
    expect(accept).toHaveBeenCalledTimes(1);
    await user.click(screen.getByRole('button', { name: 'Decline' }));
    expect(decline).toHaveBeenCalledTimes(1);
  });

  it('a ringing Join that did not land says so in a danger toast', async () => {
    const accept = vi.fn().mockResolvedValue('busy');
    setCall({
      mode: 'ringing',
      prompt: { dmGroupId: 'dm-a', callerName: 'Aiko', groupName: 'Aiko', accept, decline: vi.fn() },
    });
    const { user } = setup();
    const joins = screen.getAllByRole('button', { name: 'Join call' });
    await user.click(joins[joins.length - 1]);
    expect(await screen.findByText("Couldn't join the call. Try again.")).toBeInTheDocument();
  });

  it('rejoining: the prompt says so and has nothing to press', () => {
    setCall({ mode: 'rejoining' });
    setup();
    expect(screen.getByText('Rejoining…')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Join call' })).toBeNull();
    expect(screen.queryByRole('button', { name: 'Decline' })).toBeNull();
    expect(screen.getByRole('button', { name: 'Start call' })).toBeDisabled();
  });

  it('elsewhere: Join says it moves you from the other call, and stays enabled', async () => {
    setCall({
      mode: 'available',
      elsewhere: 'Movie Night',
      people: {
        people: [{ id: 'u-aiko', name: 'Aiko', avatarFileId: null, deafened: false, serverMuted: false }],
        count: 1,
      },
    });
    const { user } = setup();
    // The prompt's visible line and the header's visually hidden description.
    expect(screen.getAllByText('Joining moves you from Movie Night')).toHaveLength(2);
    const joins = screen.getAllByRole('button', { name: 'Join call' });
    expect(joins[0]).toBeEnabled();
    expect(joins[0]).toHaveAccessibleDescription('Joining moves you from Movie Night');
    expect(screen.getByRole('button', { name: 'Join with video' })).toHaveAccessibleDescription(
      'Joining moves you from Movie Night',
    );
    await user.click(joins[1]);
    expect(dmCall.join).toHaveBeenCalledTimes(1);
  });

  it('a refetch error that is not 403/404 keeps the cached group: the composer stays', () => {
    state.groupErrors['dm-a'] = { status: 500 };
    setup();
    expect(screen.getByTestId('dm-composer')).toBeInTheDocument();
    expect(screen.getByRole('heading', { level: 1, name: 'Aiko' })).toBeInTheDocument();
  });

  it('loading shows skeleton rows and says so, in the conversation’s header frame', () => {
    state.conversations['dm-a'] = makeConversation({ isLoading: true });
    state.groupPending.add('dm-a');
    setup();
    expect(screen.getByText('Loading messages')).toBeInTheDocument();
    expect(screen.queryByTestId('dm-composer')).toBeNull();
  });

  it.each([
    [404, 'Conversation not found', "It may have been deleted, or the link is wrong."],
    [403, "You don't have access to this conversation", "You're not a member of this conversation."],
  ])('a %s says why and leads back to the inbox', (status, title, line) => {
    notePathname('/direct-messages');
    state.conversations['dm-a'] = makeConversation({ error: { status } });
    setup(['/direct-messages', '/direct-messages/dm-a']);
    expect(screen.getByRole('heading', { name: title })).toBeInTheDocument();
    expect(screen.getByText(line)).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Go to your inbox' }));
    expect(screen.getByTestId('where')).toHaveTextContent('/direct-messages');
  });

  it('another error offers Try again', () => {
    state.conversations['dm-a'] = makeConversation({ error: new Error('network') });
    setup();
    expect(screen.getByRole('heading', { name: "Couldn't load messages" })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Try again' })).toBeInTheDocument();
  });

  it('a phone has Back to the inbox; a conversation opened from it steps back to it', () => {
    notePathname('/direct-messages');
    setup(['/direct-messages', '/direct-messages/dm-a']);
    fireEvent.click(screen.getByRole('button', { name: 'Back to the inbox' }));
    expect(screen.getByTestId('where')).toHaveTextContent('/direct-messages');
  });

  it('switches conversation with nothing carried over: A’s typing line is not B’s, and the composer is B’s', () => {
    state.conversations['dm-a'] = makeConversation({ orderedMessages: [dmMessage('m-1', 'first')], typingUserIds: ['u-aiko'] });
    state.conversations['dm-b'] = makeConversation({ orderedMessages: [dmMessage('m-2', 'second')], typingUserIds: [] });
    const { show } = setup();
    expect(screen.getByText(/is typing/)).toBeInTheDocument();
    expect(screen.getByTestId('dm-composer')).toHaveAttribute('data-target', 'dm/dm-a');
    show('dm-b');
    expect(screen.queryByText(/is typing/)).toBeNull();
    expect(screen.getByText('second')).toBeInTheDocument();
    expect(screen.queryByText('first')).toBeNull();
    expect(screen.getByTestId('dm-composer')).toHaveAttribute('data-target', 'dm/dm-b');
    expect(state.conversationCalls).toEqual(['dm-a', 'dm-b']);
  });
});

describe('DmMembersIsland', () => {
  function show(dmGroupId: string) {
    return renderWithProviders(
      <FileCacheProvider>
        <KitProvider base="#8E75FF" mode="dark" intensity="minimal">
          <UserProfileContext.Provider value={{ openProfile, closeProfile: () => undefined }}>
            <DmMembersIsland params={{ dmGroupId }} />
          </UserProfileContext.Provider>
        </KitProvider>
      </FileCacheProvider>,
      { queryClient: createTestQueryClient() },
    );
  }

  it('a 1:1 shows the other person’s profile itself, with their presence and no Message (the conversation is open)', () => {
    show('dm-a');
    expect(screen.getByRole('heading', { name: 'Aiko' })).toBeInTheDocument();
    expect(screen.getByText('@aiko')).toBeInTheDocument();
    expect(screen.getByRole('img', { name: 'Aiko, online' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'View profile' })).toBeNull();
    expect(screen.queryByRole('button', { name: 'Message' })).toBeNull();
  });

  it('a group lists its members with their presence and the reader marked', () => {
    state.presence = { 'u-aiko': true, 'u-dropbear': false };
    show('dm-g');
    expect(screen.getByRole('heading', { name: 'Members' })).toBeInTheDocument();
    expect(screen.getByText('3 members')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /^me \(you\)/ })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /^Aiko/ })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /^dropbear/ })).toBeInTheDocument();
  });

  it('a conversation that cannot be read says so instead of inventing members', () => {
    state.groupErrors['dm-missing'] = { status: 404 };
    show('dm-missing');
    expect(screen.getByRole('heading', { name: 'Conversation not found' })).toBeInTheDocument();
  });

  it('a refetch error that is not 403/404 keeps the cached group instead of the failure view', () => {
    state.groupErrors['dm-a'] = { status: 500 };
    show('dm-a');
    expect(screen.getByRole('heading', { name: 'Aiko' })).toBeInTheDocument();
    expect(screen.queryByRole('heading', { name: "Couldn't load this conversation" })).toBeNull();
  });
});
