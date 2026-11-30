/**
 * The conversation screen (C4 I2b), on faked conversations and groups: its states, the header for a 1:1 and a group,
 * the composer's DM target, Back to the inbox, and a switch from one conversation to another (nothing of the first,
 * its typing line above all, shows in the second). The right island's two shapes are here too. The chat's behaviour
 * is the shared layer's (its hooks have their own tests); this checks the screen's wiring.
 */
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { fireEvent, screen } from '@testing-library/react';
import { useLocation } from 'react-router-dom';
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
import { VoiceSessionType } from '../../../contexts/VoiceContext';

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

const voice = vi.hoisted(() => ({
  state: {
    isConnected: false,
    isConnecting: false,
    contextType: null as string | null,
    currentDmGroupId: null as string | null,
    connectingDmGroupId: null as string | null,
  },
  actions: { joinDmVoice: vi.fn() },
}));

vi.mock('../../../hooks/useVoiceConnection', () => ({
  useVoiceConnection: () => voice,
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

function ui(dmGroupId = 'dm-a') {
  return (
    <FileCacheProvider>
      <KitProvider base="#8E75FF" mode="dark" intensity="minimal">
        <UserProfileContext.Provider value={{ openProfile, closeProfile: () => undefined }}>
          <ScreenChromeContext value={NO_SCREEN_CHROME}>
            <DmConversation params={{ dmGroupId }} />
            <Where />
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

beforeEach(() => {
  mockViewport(WIDTH.phone);
  forgetRouteMemory();
  state.conversationCalls.length = 0;
  state.groupPending.clear();
  state.groupErrors = {};
  state.presence = { 'u-aiko': true };
  openProfile.mockClear();
  voice.state.isConnected = false;
  voice.state.isConnecting = false;
  voice.state.contextType = null;
  voice.state.currentDmGroupId = null;
  voice.state.connectingDmGroupId = null;
  voice.actions.joinDmVoice.mockReset().mockResolvedValue(undefined);
  state.groups = { 'dm-a': oneToOne(), 'dm-b': oneToOne('dm-b'), 'dm-g': group() };
  state.conversations = {
    'dm-a': makeConversation({ orderedMessages: [dmMessage('m-1', 'are you coming friday?')] }),
    'dm-b': makeConversation({ orderedMessages: [dmMessage('m-2', 'the other conversation')] }),
    'dm-g': makeConversation(),
  };
});

describe('DmConversation', () => {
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

  it('the header starts a call for the conversation, and reads Join call while that call runs', async () => {
    const { user, show } = setup();
    await user.click(screen.getByRole('button', { name: 'Start call' }));
    expect(voice.actions.joinDmVoice).toHaveBeenCalledWith('dm-a', 'Aiko');

    voice.state.isConnected = true;
    voice.state.contextType = VoiceSessionType.Dm;
    voice.state.currentDmGroupId = 'dm-a';
    show('dm-a');
    expect(screen.getByRole('button', { name: 'Join call' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Start call' })).toBeNull();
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

  it('a 1:1 shows the other person’s profile and opens it', () => {
    show('dm-a');
    expect(screen.getByRole('heading', { name: 'Aiko' })).toBeInTheDocument();
    expect(screen.getByText('@aiko')).toBeInTheDocument();
    expect(screen.getByText('Online')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'View profile' }));
    expect(openProfile).toHaveBeenCalledWith('u-aiko');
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
