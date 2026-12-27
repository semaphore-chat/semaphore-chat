/**
 * The community left island (shell/lounge/pieces/community/*): the views' states and accessible
 * names, and the connected island on MSW with the real data hooks and the real socket handlers.
 *
 * Real: the kit (KitProvider, AppFrame for toasts), useCommunity, useCommunityChannels,
 * useUnreadSummary, useVoiceRoomPeople, useJoinVoiceRoom, the socket handlers. Fake: the voice
 * context (state and actions), the call bar model, permissions, the current user, the member count
 * and authenticated images.
 */
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { Profiler, type ReactNode } from 'react';
import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { ThemeProvider, createTheme } from '@mui/material/styles';
import { MemoryRouter, useLocation, useNavigationType } from 'react-router-dom';
import { http, HttpResponse } from 'msw';
import { server } from '../../msw/server';
import { createTestQueryClient, createChannel } from '../../test-utils';
import type { MockSocket } from '../../test-utils/mockSocket';
import { createTestHubWrapper } from '../../test-utils/wrappers';
import { createEventBus } from '../../../socket-hub/emitter';

vi.mock('../../../api-client/client.gen', async (importOriginal) => {
  const { createClient, createConfig } = await import('../../../api-client/client');
  return {
    ...(await importOriginal<Record<string, unknown>>()),
    client: createClient(createConfig({ baseUrl: 'http://localhost:3000' })),
  };
});

const mocks = vi.hoisted(() => ({
  voiceState: {} as Record<string, unknown>,
  joinVoiceChannel: vi.fn(),
  leaveVoiceChannel: vi.fn(),
  permissions: new Set<string>(),
  connect: true,
  callBar: null as unknown,
  aroundCount: 9 as number | null,
  notice: null as unknown,
  activeCall: null as null | { communityId: string | null; leave: () => void },
  touch: false,
  role: 'USER',
}));
vi.mock('../../../data/touchFirst', () => ({ useTouchFirst: () => mocks.touch }));
vi.mock('../../../hooks/useVoiceConnection', () => ({
  useVoiceConnection: () => ({
    state: mocks.voiceState,
    actions: { joinVoiceChannel: mocks.joinVoiceChannel, leaveVoiceChannel: mocks.leaveVoiceChannel },
  }),
}));
vi.mock('../../../data/callBar', () => ({ useCallBarModel: () => mocks.callBar, useActiveChannelCall: () => mocks.activeCall }));
vi.mock('../../../data/voiceNotice', () => ({ useVoiceNotice: () => mocks.notice }));
vi.mock('../../../features/roles/useUserPermissions', () => ({
  useCanPerformAction: (_type: string, _id: string | undefined, action: string) => mocks.permissions.has(action),
  useMyInstanceRoles: () => ({ data: { roles: [] }, isLoading: false }),
}));
// The settings menu's gate, from the same permission set (its own logic is tested in data/communitySettings.test).
vi.mock('../../../data/communitySettings', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../../../data/communitySettings')>();
  return {
    ...actual,
    useCommunitySettingsAccess: () => ({ ...actual.communitySettingsAccess(mocks.permissions, new Set()), ready: true }),
  };
});
vi.mock('../../../hooks/useChannelPermissions', () => ({
  useChannelPermissions: () => ({ can: (capability: string) => (capability === 'connect' ? mocks.connect : true) }),
}));
vi.mock('../../../data/members', async (importOriginal) => ({
  ...(await importOriginal<Record<string, unknown>>()),
  useCommunityPresence: () => ({ data: mocks.aroundCount === null ? undefined : { onlineCount: mocks.aroundCount } }),
}));
vi.mock('../../../hooks/useCurrentUser', () => ({
  useCurrentUser: () => ({ user: { id: 'u-alexk', username: 'alexk', displayName: null, avatarUrl: null, status: 'chilling', role: mocks.role } }),
}));
vi.mock('../../../hooks/useAuthenticatedImage', () => ({ useAuthenticatedImage: () => ({ blobUrl: null }) }));
const mockPlaySound = vi.fn();
vi.mock('../../../hooks/useSound', () => ({ playSound: (...args: unknown[]) => mockPlaySound(...args), Sounds: { error: 'error' } }));
vi.mock('../../../utils/logger', () => ({
  logger: { dev: vi.fn(), info: vi.fn(), warn: vi.fn(), error: vi.fn(), debug: vi.fn() },
}));

import { AppFrame, KitProvider, personColour } from '../../../kit';
import { SpeakingContext } from '../../../contexts/SpeakingContextDef';
import { userControllerGetProfileQueryKey } from '../../../api-client/@tanstack/react-query.gen';
import { handleNewMessage } from '../../../socket-hub/handlers/messageHandlers';
import { handleVoiceUserJoined } from '../../../socket-hub/handlers/voiceHandlers';
import { CommunityLeft } from '../../../shell/lounge/pieces/community/CommunityLeft';
import { NO_SCREEN_CHROME, ScreenChromeContext, type ScreenChrome } from '../../../shell/lounge/screen';
import { forgetVoiceChannels, knownVoiceChannels } from '../../../shell/voiceChannelMemory';
import { CommunityHeader } from '../../../shell/lounge/pieces/community/CommunityHeader';
import { VoiceRoomCard } from '../../../shell/lounge/pieces/community/VoiceRoomCard';
import { UserCard, UserCardConnected } from '../../../shell/lounge/pieces/community/UserCard';
import { SignOutQuestionHost } from '../../../shell/lounge/pieces/signOutConfirm';
import { ChannelSection } from '../../../shell/lounge/pieces/community/ChannelSection';
import { callFromModel, callState } from '../../../shell/lounge/pieces/community/lines';
import { aroundLine } from '../../../shell/lounge/pieces/community/lines';
import { setPendingVoiceJoin } from '../../../data/voiceJoin';
import type { UserPresenceResponseDto } from '../../../api-client/types.gen';

/** A load face for a view (the connected pieces get theirs from useQueryLoadState). */
function loadController(status: 'pending' | 'error' | 'success', empty: boolean, retry: () => void) {
  return {
    status: status === 'pending' ? ('loading' as const) : status === 'error' ? ('error' as const) : empty ? ('empty' as const) : ('ready' as const),
    error: null,
    retryable: true,
    refreshByUser: false,
    refresh: () => undefined,
    retry,
  };
}

const BASE = 'http://localhost:3000';
const CREATED = '2026-01-01T00:00:00.000Z';
const general = createChannel({ id: 'ch-general', name: 'general', communityId: 'c-1', position: 0, createdAt: CREATED });
const clips = createChannel({ id: 'ch-clips', name: 'clips', communityId: 'c-1', position: 1, createdAt: CREATED });
const lfg = createChannel({ id: 'ch-lfg', name: 'lfg', communityId: 'c-1', position: 2, createdAt: CREATED });
const mods = createChannel({ id: 'ch-mods', name: 'mods', communityId: 'c-1', position: 3, isPrivate: true, createdAt: CREATED });
const squad = createChannel({ id: 'vc-squad', name: 'Squad Up', type: 'VOICE', communityId: 'c-1', position: 0, createdAt: CREATED });

const presenceUser = (id: string, name: string) => ({
  id,
  username: name,
  displayName: name,
  avatarUrl: null,
  joinedAt: CREATED,
  isDeafened: false,
  isServerMuted: false,
});

interface ServerSetup {
  channels?: unknown[];
  counts?: unknown[];
  community?: () => Response;
  squadPeople?: ReturnType<typeof presenceUser>[];
}

function serve({
  channels = [general, clips, lfg, squad],
  counts = [{ channelId: 'ch-clips', communityId: 'c-1', unreadCount: 4, mentionCount: 2 }],
  community = () => HttpResponse.json({ id: 'c-1', name: 'Couch Co-op', description: null, avatar: null, banner: null, createdAt: CREATED }),
  squadPeople = [presenceUser('u-dropbear', 'dropbear')],
}: ServerSetup = {}) {
  server.use(
    http.get(`${BASE}/api/community/c-1`, community),
    http.get(`${BASE}/api/channels/community/c-1`, () => HttpResponse.json(channels)),
    http.get(`${BASE}/api/read-receipts/unread-counts`, () => HttpResponse.json(counts)),
    http.get(`${BASE}/api/channels/vc-squad/voice-presence`, () =>
      HttpResponse.json({ channelId: 'vc-squad', users: squadPeople, count: squadPeople.length }),
    ),
  );
}

let location = '';
let navigationType = '';
function LocationProbe(): null {
  location = useLocation().pathname;
  navigationType = useNavigationType();
  return null;
}

function Kit({ children }: { children: ReactNode }) {
  return (
    <ThemeProvider theme={createTheme()}>
      <KitProvider base="#8E75FF" mode="dark" intensity="minimal">
        {children}
      </KitProvider>
    </ThemeProvider>
  );
}

function renderLeft(channelId: string | null = 'ch-general', chrome?: ScreenChrome, initialPath = '/community/c-1', socket: MockSocket | null = null) {
  const queryClient = createTestQueryClient();
  queryClient.setQueryData(userControllerGetProfileQueryKey(), { id: 'u-alexk', username: 'alexk' } as never);
  const Hub = createTestHubWrapper({ queryClient, eventBus: createEventBus(), socket });
  const user = userEvent.setup();
  const result = render(
    <Hub>
      <MemoryRouter initialEntries={[initialPath]}>
        <Kit>
          <SpeakingContext.Provider value={{ speakingMap: new Map(), isSpeaking: () => false }}>
            <AppFrame>
              <nav aria-label="Community">
                {chrome === undefined ? (
                  <CommunityLeft communityId="c-1" channelId={channelId} />
                ) : (
                  <ScreenChromeContext value={chrome}>
                    <CommunityLeft communityId="c-1" channelId={channelId} />
                  </ScreenChromeContext>
                )}
              </nav>
            </AppFrame>
            <LocationProbe />
          </SpeakingContext.Provider>
        </Kit>
      </MemoryRouter>
    </Hub>,
  );
  return { queryClient, user, ...result };
}

const consoleError = vi.spyOn(console, 'error');

beforeEach(() => {
  vi.clearAllMocks();
  consoleError.mockClear();
  mocks.voiceState = { isConnected: false, isConnecting: false, currentChannelId: null, room: null };
  mocks.permissions = new Set();
  mocks.connect = true;
  mocks.callBar = null;
  mocks.aroundCount = 9;
  mocks.notice = null;
  mocks.activeCall = null;
  mocks.touch = false;
  mocks.joinVoiceChannel.mockResolvedValue(undefined);
  act(() => setPendingVoiceJoin(null));
  location = '';
  navigationType = '';
  // The user card reads your own presence.
  server.use(
    http.get(`${BASE}/api/presence/user/u-alexk`, () =>
      HttpResponse.json<UserPresenceResponseDto>({ userId: 'u-alexk', isOnline: true, status: 'online' }),
    ),
  );
});

afterEach(() => {
  mocks.role = 'USER';
  // Module state: a failed test must not leak noted voice ids or a pending join into the next one.
  forgetVoiceChannels();
  act(() => setPendingVoiceJoin(null));
  expect(consoleError).not.toHaveBeenCalled();
});

const weight = (element: HTMLElement) => Number(getComputedStyle(element).fontWeight);
/** A row's main line: the element whose own first text is the channel's name (its name adds hidden words after). */
const line = (name: string) => screen.getAllByText((_, el) => !!el && el.childNodes[0]?.nodeValue === name)[0];

describe('CommunityLeft (connected)', () => {
  it('a plain member: the header is a heading, not a button; the menu offers Mark all as read and Leave community', async () => {
    serve();
    const { user } = renderLeft();
    const heading = await screen.findByRole('heading', { name: 'Couch Co-op', level: 2 });
    expect(heading.closest('button, a')).toBeNull();
    expect(screen.getByText('9 online')).toBeInTheDocument();
    await user.click(await screen.findByRole('button', { name: 'Couch Co-op, community menu' }));
    const menu = await screen.findByRole('menu', { name: 'Couch Co-op menu' });
    expect(within(menu).getAllByRole('menuitem').map((item) => item.textContent)).toEqual(['Mark all as read', 'Entrance sound', 'Leave community']);
  });

  it.each([
    { name: 'in it', mine: [{ id: 'c-1', name: 'Couch Co-op' }], items: ['Mark all as read', 'Entrance sound', 'Leave community'] },
    { name: 'not a member', mine: [{ id: 'other', name: 'Other' }], items: ['Mark all as read', 'Leave community'] },
  ])('a server owner $name: Entrance sound only with a membership to keep it with', async ({ mine, items }) => {
    mocks.role = 'OWNER';
    serve();
    let asked = false;
    server.use(http.get(`${BASE}/api/community/mine`, () => ((asked = true), HttpResponse.json(mine))));
    const { user } = renderLeft();
    await screen.findByRole('heading', { name: 'Couch Co-op', level: 2 });
    await waitFor(() => expect(asked).toBe(true));
    await user.click(await screen.findByRole('button', { name: 'Couch Co-op, community menu' }));
    const menu = await screen.findByRole('menu', { name: 'Couch Co-op menu' });
    await waitFor(() => expect(within(menu).getAllByRole('menuitem').map((item) => item.textContent)).toEqual(items));
  });

  it('only the channels the server returned: a private channel the user is not in never shows', async () => {
    serve({ channels: [general, clips, squad] });
    renderLeft();
    await screen.findByRole('link', { name: /^clips\b/ });
    expect(screen.getAllByRole('link').map((a) => a.getAttribute('href'))).toEqual([
      '#/community/c-1/channel/ch-general',
      '#/community/c-1/channel/ch-clips',
    ]);
    // The voice room is there too (its row is a button: it joins).
    expect(screen.getByRole('button', { name: 'Join Squad Up' })).toBeInTheDocument();
    expect(screen.queryByText('mods')).toBeNull();
  });

  it('with UPDATE_COMMUNITY: the menu offers Community settings, which opens the new settings', async () => {
    mocks.permissions = new Set(['UPDATE_COMMUNITY']);
    serve();
    const { user } = renderLeft();
    const button = await screen.findByRole('button', { name: 'Couch Co-op, community menu' });
    expect(button).toHaveAttribute('aria-haspopup', 'menu');
    expect(button).toHaveAttribute('aria-expanded', 'false');
    await user.click(button);
    const menu = await screen.findByRole('menu', { name: 'Couch Co-op menu' });
    expect(within(menu).getAllByRole('menuitem').map((item) => item.textContent)).toEqual(['Mark all as read', 'Entrance sound', 'Community settings', 'Leave community']);
    await user.click(within(menu).getByRole('menuitem', { name: 'Community settings' }));
    await waitFor(() => expect(location).toBe('/community/c-1/settings'));
  });

  it('any section to manage offers the settings (invites only, as Discord); reading the members does not', async () => {
    mocks.permissions = new Set(['CREATE_INVITE']);
    serve();
    const first = renderLeft();
    expect(await screen.findByRole('button', { name: 'Couch Co-op, community menu' })).toBeInTheDocument();
    first.unmount();
    mocks.permissions = new Set(['READ_MEMBER', 'READ_SOUNDBOARD_SOUND', 'READ_ALIAS_GROUP']);
    const { user } = renderLeft();
    await user.click(await screen.findByRole('button', { name: 'Couch Co-op, community menu' }));
    const menu = await screen.findByRole('menu', { name: 'Couch Co-op menu' });
    expect(within(menu).queryByRole('menuitem', { name: 'Community settings' })).toBeNull();
  });

  describe('Mark all as read', () => {
    const counts = [
      { channelId: 'ch-clips', communityId: 'c-1', unreadCount: 4, mentionCount: 2 },
      { channelId: 'ch-lfg', communityId: 'c-1', unreadCount: 3, mentionCount: 0 },
    ];
    const openMenu = async (user: ReturnType<typeof userEvent.setup>) =>
      user.click(await screen.findByRole('button', { name: 'Couch Co-op, community menu' }));
    const item = () => screen.findByRole('menuitem', { name: 'Mark all as read' });

    it('clears the channel rows from the answer', async () => {
      serve({ counts });
      let marked = false;
      server.use(
        http.post(`${BASE}/api/read-receipts/communities/c-1/mark-read`, () => {
          marked = true;
          server.use(http.get(`${BASE}/api/read-receipts/unread-counts`, () => HttpResponse.json([])));
          return HttpResponse.json(
            counts.map((c) => ({ channelId: c.channelId, lastReadMessageId: 'm', lastReadAt: '2026-01-01T00:00:00Z' })),
          );
        }),
      );
      const { user } = renderLeft();
      await screen.findByRole('link', { name: /^clips, unread, 2 mentions/ });
      await openMenu(user);
      expect(await item()).not.toHaveAttribute('aria-disabled', 'true');
      await user.click(await item());
      expect(await screen.findByRole('link', { name: 'clips' })).toBeInTheDocument();
      expect(marked).toBe(true);
    });

    it('is off with nothing unread', async () => {
      serve({ counts: [] });
      const { user } = renderLeft();
      await openMenu(user);
      expect(await item()).toHaveAttribute('aria-disabled', 'true');
    });

    it('a failure says so in a toast', async () => {
      serve({ counts });
      server.use(http.post(`${BASE}/api/read-receipts/communities/c-1/mark-read`, () => HttpResponse.json({}, { status: 500 })));
      const { user } = renderLeft();
      await screen.findByRole('link', { name: /^clips, unread, 2 mentions/ });
      await openMenu(user);
      await user.click(await item());
      expect((await screen.findAllByText("Couldn't mark all channels as read. Try again.")).length).toBeGreaterThan(0);
      expect(screen.getByRole('link', { name: /^clips, unread, 2 mentions/ })).toBeInTheDocument();
    });
  });

  describe('Leave community', () => {
    const OWNER = "The owner can't leave the community. Transfer ownership first, or delete the community.";
    const openLeave = async (user: ReturnType<typeof userEvent.setup>) => {
      await user.click(await screen.findByRole('button', { name: 'Couch Co-op, community menu' }));
      await user.click(await screen.findByRole('menuitem', { name: 'Leave community' }));
      return screen.findByRole('dialog', { name: 'Leave Couch Co-op?' });
    };

    it('asks first, naming the community and what is lost; Cancel leaves nothing', async () => {
      serve();
      const left = vi.fn();
      server.use(http.delete(`${BASE}/api/membership/leave/c-1`, () => { left(); return new HttpResponse(null, { status: 204 }); }));
      const { user } = renderLeft();
      const dialog = await openLeave(user);
      expect(dialog).toHaveTextContent("You'll lose access to its channels and messages. To come back, you'll need a new invite.");
      expect(dialog).not.toHaveTextContent('voice call');
      await user.click(within(dialog).getByRole('button', { name: 'Cancel' }));
      await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
      expect(left).not.toHaveBeenCalled();
    });

    it('in a call there: says the call ends too, and ends it once the server agrees; then home', async () => {
      serve();
      const leave = vi.fn();
      mocks.activeCall = { communityId: 'c-1', leave };
      let answer!: () => void;
      server.use(
        http.delete(`${BASE}/api/membership/leave/c-1`, () => new Promise<Response>((resolve) => {
          answer = () => resolve(new HttpResponse(null, { status: 204 }));
        })),
      );
      const { user } = renderLeft();
      const dialog = await openLeave(user);
      expect(dialog).toHaveTextContent("You'll also leave the voice call.");
      await user.click(within(dialog).getByRole('button', { name: 'Leave community' }));
      // Nothing goes before the server agrees: the community and the call stay.
      await waitFor(() => expect(answer).toBeDefined());
      expect(leave).not.toHaveBeenCalled();
      expect(location).toBe('/community/c-1');
      // (The dialog is modal: the island behind it is hidden from the accessibility tree.)
      expect(screen.getByRole('heading', { name: 'Couch Co-op', level: 2, hidden: true })).toBeInTheDocument();
      answer();
      await waitFor(() => expect(location).toBe('/'));
      expect(leave).toHaveBeenCalledTimes(1);
      expect(await screen.findByText('Left Couch Co-op')).toBeInTheDocument();
    });

    it('a call in another community stays, and is not mentioned', async () => {
      serve();
      const leave = vi.fn();
      mocks.activeCall = { communityId: 'c-2', leave };
      server.use(http.delete(`${BASE}/api/membership/leave/c-1`, () => new HttpResponse(null, { status: 204 })));
      const { user } = renderLeft();
      const dialog = await openLeave(user);
      expect(dialog).not.toHaveTextContent('voice call');
      await user.click(within(dialog).getByRole('button', { name: 'Leave community' }));
      await waitFor(() => expect(location).toBe('/'));
      expect(leave).not.toHaveBeenCalled();
    });

    it("the owner is refused: the server's words in the dialog, and the community stays", async () => {
      serve();
      server.use(
        http.delete(`${BASE}/api/membership/leave/c-1`, () =>
          HttpResponse.json({ statusCode: 403, message: OWNER, errorCode: 'FORBIDDEN' }, { status: 403 }),
        ),
      );
      const { user } = renderLeft();
      const dialog = await openLeave(user);
      await user.click(within(dialog).getByRole('button', { name: 'Leave community' }));
      expect(await within(dialog).findByText(OWNER)).toBeInTheDocument();
      expect(location).toBe('/community/c-1');
    });
  });

  it('channel rows: links to the channel routes, the selected one current, mentions counted, private marked', async () => {
    serve({ channels: [general, clips, mods, squad] });
    renderLeft('ch-general');
    const clipsLink = await screen.findByRole('link', { name: /^clips\b/ });
    expect(clipsLink).toHaveAttribute('href', '#/community/c-1/channel/ch-clips');
    expect(screen.getByRole('link', { name: /^general\b/ })).toHaveAttribute('aria-current', 'page');
    expect(await screen.findByRole('img', { name: '2 mentions' })).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'mods, private' })).toBeInTheDocument();
    // The row's name carries what it shows
    expect(screen.getByRole('link', { name: 'clips, unread, 2 mentions' })).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'general' })).toBeInTheDocument();
    // Unread is bold, read is not
    await waitFor(() => expect(weight(line('clips'))).toBeGreaterThan(weight(line('mods'))));
  });

  it('badges count text channels only (channelType): a voice room with unread and mentions shows neither', async () => {
    serve({
      counts: [
        { channelId: 'vc-squad', communityId: 'c-1', channelType: 'VOICE', unreadCount: 5, mentionCount: 3 },
        { channelId: 'ch-clips', communityId: 'c-1', channelType: 'TEXT', unreadCount: 1, mentionCount: 1 },
      ],
    });
    renderLeft();
    expect(await screen.findByRole('img', { name: '1 mention' })).toBeInTheDocument();
    expect(screen.queryByRole('img', { name: /3 mentions/ })).toBeNull();
    expect(screen.getAllByRole('img', { name: /mention/ })).toHaveLength(1);
    const room = screen.getByRole('button', { name: 'Join Squad Up' }).closest('[data-voice-room]')!;
    expect(within(room as HTMLElement).queryByText(/\b[35]\b/)).toBeNull();
  });

  it('the selected channel shows no unread or mention even with counts', async () => {
    serve();
    renderLeft('ch-clips');
    await screen.findByRole('link', { name: /^clips\b/ });
    await waitFor(() => expect(screen.getByRole('link', { name: /^clips\b/ })).toHaveAttribute('aria-current', 'page'));
    expect(screen.queryByRole('img', { name: /mention/ })).toBeNull();
  });

  it('a new message (the real socket handler) bolds its channel', async () => {
    let counts: unknown[] = [];
    server.use(http.get(`${BASE}/api/read-receipts/unread-counts`, () => HttpResponse.json(counts)));
    serve({ counts: [] });
    server.use(http.get(`${BASE}/api/read-receipts/unread-counts`, () => HttpResponse.json(counts)));
    const { queryClient } = renderLeft();
    await screen.findByRole('link', { name: 'lfg' });
    const readWeight = weight(line('lfg'));
    counts = [{ channelId: 'ch-lfg', communityId: 'c-1', unreadCount: 1, mentionCount: 0 }];
    await act(async () => {
      await handleNewMessage(
        { message: { id: 'm-1', channelId: 'ch-lfg', directMessageGroupId: null, authorId: 'u-dropbear' } as never },
        queryClient,
      );
    });
    await waitFor(() => expect(weight(line('lfg'))).toBeGreaterThan(readWeight));
    expect(screen.getByRole('link', { name: 'lfg, unread' })).toBeInTheDocument();
  });

  it('a voice join (the real socket handler) adds the person to the room\'s rows', async () => {
    serve();
    const { queryClient } = renderLeft();
    expect(await screen.findByText('dropbear')).toBeInTheDocument();
    act(() => {
      handleVoiceUserJoined(
        { channelId: 'vc-squad', user: { id: 'u-aiko', username: 'aiko', displayName: 'aiko', isDeafened: false, isServerMuted: false } } as never,
        queryClient,
      );
    });
    const rows = await screen.findByRole('list', { name: 'In Squad Up' });
    await waitFor(() => expect(within(rows).getAllByRole('listitem').map((row) => row.getAttribute('data-room-person'))).toEqual(['u-dropbear', 'u-aiko']));
    expect(within(rows).getByText('aiko')).toBeInTheDocument();
  });

  it('Join joins once through the shared join and opens the room\'s stage', async () => {
    serve();
    // A real join is still running at the second click of a double click.
    let finish: () => void = () => {};
    mocks.joinVoiceChannel.mockReturnValue(new Promise<void>((resolve) => (finish = resolve)));
    const { user } = renderLeft();
    await user.dblClick(await screen.findByRole('button', { name: 'Join Squad Up' }));
    expect(mocks.joinVoiceChannel).toHaveBeenCalledTimes(1);
    expect(mocks.joinVoiceChannel).toHaveBeenCalledWith('vc-squad', 'Squad Up', 'c-1', false, CREATED, undefined);
    expect(location).toBe('/community/c-1/channel/vc-squad');
    await act(async () => finish());
  });

  it("while another room's join is pending, a press opens this room without joining it (native's guard)", async () => {
    serve();
    setPendingVoiceJoin('vc-other');
    const { user } = renderLeft();
    await user.click(await screen.findByRole('button', { name: 'Join Squad Up' }));
    expect(mocks.joinVoiceChannel).not.toHaveBeenCalled();
    expect(location).toBe('/community/c-1/channel/vc-squad');
  });

  it('Join on the room already on screen replaces the history entry, not a duplicate one', async () => {
    serve();
    const { user } = renderLeft('vc-squad', undefined, '/community/c-1/channel/vc-squad');
    await user.click(await screen.findByRole('button', { name: 'Join Squad Up' }));
    expect(location).toBe('/community/c-1/channel/vc-squad');
    expect(navigationType).toBe('REPLACE');
  });

  it('the room on screen is the selected row, and it still joins (its pre-join is open)', async () => {
    serve();
    renderLeft('vc-squad', undefined, '/community/c-1/channel/vc-squad');
    const row = await screen.findByRole('button', { name: 'Join Squad Up' });
    expect(row).toHaveAttribute('aria-current', 'true');
    expect(mocks.joinVoiceChannel).not.toHaveBeenCalled();
  });

  it("a failed join raises no toast here: the call slot's voice notice is the one place it shows", async () => {
    mocks.joinVoiceChannel.mockRejectedValue(new Error('nope'));
    serve();
    const { user } = renderLeft();
    await user.click(await screen.findByRole('button', { name: 'Join Squad Up' }));
    await waitFor(() => expect(mockPlaySound).toHaveBeenCalledWith('error'));
    expect(screen.queryByText(/Couldn't join/)).toBeNull();
    expect(screen.queryByRole('button', { name: 'Try again' })).toBeNull();
    // The row is usable again (no spinner left behind).
    await waitFor(() => expect(screen.queryByRole('status', { name: 'Joining Squad Up' })).toBeNull());
    expect(screen.getByRole('button', { name: 'Join Squad Up' })).toBeInTheDocument();
  });

  it('no Join where the classic pre-join screen would refuse (no connect permission): the row only opens the room', async () => {
    mocks.connect = false;
    serve();
    const { user } = renderLeft();
    await user.click(await screen.findByRole('button', { name: "Squad Up, you can't join this room" }));
    expect(screen.queryByRole('button', { name: 'Join Squad Up' })).toBeNull();
    expect(mocks.joinVoiceChannel).not.toHaveBeenCalled();
    expect(location).toBe('/community/c-1/channel/vc-squad');
  });

  it('in the room: the row only opens the stage (no join, no Leave: leaving is the call bar\'s)', async () => {
    mocks.voiceState = { isConnected: true, isConnecting: false, currentChannelId: 'vc-squad', room: null };
    serve();
    const { user } = renderLeft();
    const row = await screen.findByRole('button', { name: 'Squad Up, open the room' });
    // Connected while a text channel is on screen: strong, not the selected pill.
    expect(row).not.toHaveAttribute('aria-current');
    expect(screen.queryByRole('button', { name: /^Leave/ })).toBeNull();
    await user.click(row);
    expect(mocks.joinVoiceChannel).not.toHaveBeenCalled();
    expect(mocks.leaveVoiceChannel).not.toHaveBeenCalled();
    expect(location).toBe('/community/c-1/channel/vc-squad');
  });

  it('the channel list is one Tab stop; Down, End and Home move along it', async () => {
    serve();
    const { user } = renderLeft('ch-clips');
    await screen.findByRole('link', { name: /^lfg\b/ });
    // The channel rows' own links (the room cards' name links are outside the list's roving Tab stop).
    const links = screen.getAllByRole('link').filter((link) => /\/channel\/ch-/.test(link.getAttribute('href') ?? ''));
    expect(links.filter((link) => link.tabIndex === 0)).toHaveLength(1);
    act(() => screen.getByRole('link', { name: /^clips\b/ }).focus());
    await user.keyboard('{ArrowDown}');
    expect(screen.getByRole('link', { name: /^lfg\b/ })).toHaveFocus();
    await user.keyboard('{Home}');
    expect(screen.getByRole('link', { name: /^general\b/ })).toHaveFocus();
    await user.keyboard('{End}');
    expect(screen.getByRole('link', { name: /^lfg\b/ })).toHaveFocus();
  });

  it('not a member (403): says so and offers the way back', async () => {
    serve({ community: () => HttpResponse.json({ statusCode: 403, message: 'Forbidden' }, { status: 403 }) });
    const { user } = renderLeft();
    expect(await screen.findByRole('heading', { name: "You're not a member of this community" })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Go to your communities' }));
    await waitFor(() => expect(location).toBe('/communities'));
  });

  it('channels that fail to load show the error with Try again, which loads them', async () => {
    let fail = true;
    serve();
    server.use(
      http.get(`${BASE}/api/channels/community/c-1`, () =>
        fail ? HttpResponse.json({ statusCode: 500 }, { status: 500 }) : HttpResponse.json([general]),
      ),
    );
    const { user } = renderLeft();
    expect(await screen.findByText("Couldn't load channels")).toBeInTheDocument();
    fail = false;
    await user.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByRole('link', { name: /^general\b/ })).toBeInTheDocument();
  });

  it('no channels: the empty state; someone who may create one gets the heading\'s "+", not a button in the list', async () => {
    mocks.permissions = new Set(['CREATE_CHANNEL', 'UPDATE_COMMUNITY']);
    serve({ channels: [] });
    renderLeft(null);
    expect(await screen.findByText(/No channels yet/)).toBeInTheDocument();
    expect(screen.getAllByRole('button', { name: 'Create channel' })).toHaveLength(1);
    expect(screen.queryByRole('link', { name: /create channel/i })).toBeNull();
  });
});

describe('CommunityLeft (managing channels, U3a part 2)', () => {
  it('a plain member has no "+" and no gear', async () => {
    serve();
    renderLeft();
    await screen.findByRole('link', { name: /^clips\b/ });
    expect(screen.queryByRole('button', { name: 'Create channel' })).toBeNull();
    expect(screen.queryByRole('button', { name: 'Create voice room' })).toBeNull();
    expect(screen.queryByRole('button', { name: /^Edit / })).toBeNull();
  });

  it('CREATE_CHANNEL: the "+" on Channels opens Create channel on Text; the one on Voice rooms on Voice', async () => {
    mocks.permissions = new Set(['CREATE_CHANNEL']);
    serve();
    const { user } = renderLeft();
    await user.click(await screen.findByRole('button', { name: 'Create channel' }));
    let dialog = await screen.findByRole('dialog', { name: 'Create channel' });
    expect(within(dialog).getByRole('radio', { name: /Text/ })).toBeChecked();
    await user.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Create channel' })).toBeNull());
    await user.click(screen.getByRole('button', { name: 'Create voice room' }));
    dialog = await screen.findByRole('dialog', { name: 'Create channel' });
    expect(within(dialog).getByRole('radio', { name: /Voice/ })).toBeChecked();
    expect(screen.queryByRole('button', { name: /^Edit / })).toBeNull();
  });

  it('UPDATE_CHANNEL: a gear on each channel and room opens its editor; no "+" without CREATE_CHANNEL', async () => {
    mocks.permissions = new Set(['UPDATE_CHANNEL']);
    serve();
    const { user } = renderLeft();
    await user.click(await screen.findByRole('button', { name: 'Edit #clips' }));
    const dialog = await screen.findByRole('dialog', { name: 'Edit #clips' });
    expect(within(dialog).getByRole('textbox', { name: /Channel name/ })).toHaveValue('clips');
    await user.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Edit #clips' })).toBeNull());
    await user.click(screen.getByRole('button', { name: 'Edit Squad Up' }));
    expect(await screen.findByRole('dialog', { name: 'Edit Squad Up' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Create channel' })).toBeNull();
  });

  it('the gear is outside the row\'s link and out of the Tab order: the list stays one Tab stop', async () => {
    mocks.permissions = new Set(['UPDATE_CHANNEL']);
    serve();
    renderLeft();
    const gear = await screen.findByRole('button', { name: 'Edit #clips' });
    expect(gear.closest('a')).toBeNull();
    expect(gear).toHaveAttribute('tabindex', '-1');
  });
});

describe('CommunityLeft (the phone community home, PR 9b)', () => {
  it('the header\'s "N online" opens the frame\'s members', async () => {
    serve();
    const showRight = vi.fn();
    const { user } = renderLeft('ch-general', { ...NO_SCREEN_CHROME, rightOpen: false, showRight });
    await user.click(await screen.findByRole('button', { name: '9 online, show members' }));
    // `showRight` opens them and moves focus into the island (the button goes away at wide).
    expect(showRight).toHaveBeenCalledTimes(1);
  });

  it("notes the voice rooms' channel ids as the channel screen's first-render hint, not the text channels", async () => {
    forgetVoiceChannels();
    serve();
    renderLeft();
    await screen.findByRole('heading', { name: 'Couch Co-op', level: 2 });
    await waitFor(() => expect(knownVoiceChannels().has('vc-squad')).toBe(true));
    expect(knownVoiceChannels().has('ch-general')).toBe(false);
  });

  it('a tapped channel row is busy while its screen loads; a hash change elsewhere clears it', async () => {
    serve();
    const { user } = renderLeft(null);
    const clipsLink = await screen.findByRole('link', { name: /^clips\b/ });
    expect(clipsLink).not.toHaveAttribute('aria-busy');
    await user.click(clipsLink);
    expect(screen.getByRole('link', { name: /^clips\b/ })).toHaveAttribute('aria-busy', 'true');
    expect(screen.getByRole('link', { name: /^general\b/ })).not.toHaveAttribute('aria-busy');
    // Back before the chat showed (or any other link): the row is no longer waiting.
    act(() => {
      window.location.hash = '#/community/c-1';
      window.dispatchEvent(new HashChangeEvent('hashchange'));
    });
    await waitFor(() => expect(screen.getByRole('link', { name: /^clips\b/ })).not.toHaveAttribute('aria-busy'));
  });
});

describe('CommunityLeft (review fixes)', () => {
  it('loaded channels stay when a background refetch fails; a toast says so, not the error face', async () => {
    serve();
    const { queryClient } = renderLeft();
    await screen.findByRole('link', { name: /^clips\b/ });
    server.use(http.get(`${BASE}/api/channels/community/c-1`, () => HttpResponse.json({ statusCode: 500 }, { status: 500 })));
    await act(async () => {
      await queryClient.refetchQueries({ queryKey: [{ _id: 'channelsControllerFindAllForCommunity' }] }).catch(() => undefined);
    });
    expect((await screen.findAllByText(/Couldn't refresh/)).length).toBeGreaterThan(0);
    expect(screen.queryByText("Couldn't load channels")).toBeNull();
    expect(screen.getByRole('link', { name: /^clips\b/ })).toBeInTheDocument();
  });

  it('an announcement channel wears the megaphone and says so in its name', async () => {
    const news = createChannel({ id: 'ch-news', name: 'news', communityId: 'c-1', position: 3, preset: 'ANNOUNCEMENT', createdAt: CREATED });
    serve({ channels: [general, news, squad] });
    renderLeft();
    expect(await screen.findByRole('link', { name: 'news, announcement channel' })).toBeInTheDocument();
  });

  it('in the room on another device: presence lists you, this device is not connected: "(you)", Join stays', async () => {
    serve({ squadPeople: [presenceUser('u-alexk', 'alexk'), presenceUser('u-dropbear', 'dropbear')] });
    renderLeft();
    expect(await screen.findByText('alexk (you)')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Join Squad Up' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Squad Up, open the room' })).toBeNull();
  });
});

describe('the pieces (views)', () => {
  const noop = () => undefined;

  it('header: loading shows no name; a null count shows no number', () => {
    const { rerender } = render(
      <Kit>
        <CommunityHeader name={null} aroundCount={null} actions={[]} onAction={noop} />
      </Kit>,
    );
    expect(screen.queryByRole('heading')).toBeNull();
    rerender(
      <Kit>
        <CommunityHeader name="Couch Co-op" aroundCount={null} actions={[]} onAction={noop} />
      </Kit>,
    );
    expect(screen.getByRole('heading', { name: 'Couch Co-op' })).toBeInTheDocument();
    expect(screen.queryByText(/around/)).toBeNull();
    expect(aroundLine(1204)).toBe('1,204 online');
  });

  const roomProps = {
    name: 'Squad Up',
    youId: 'me',
    speaking: new Set<string>(),
    youAreHere: false,
    open: false,
    canJoin: true,
    joining: false,
    onJoin: noop,
    onOpen: noop,
  };

  it('voice room: one row per person, "(you)" for you, rings only in your own room and never on a muted or deafened person', () => {
    const people = [
      { id: 'u-dropbear', name: 'dropbear' },
      { id: 'u-pri', name: 'pri', muted: true },
      { id: 'u-aiko', name: 'aiko', deafened: true },
      { id: 'me', name: 'alexk' },
    ];
    const speaking = new Set(['u-dropbear', 'u-pri', 'u-aiko', 'me']);
    const rings = () => [...document.querySelectorAll('[data-room-speaking]')].map((ring) => ring.closest('li')?.getAttribute('data-room-person'));
    const { rerender } = render(
      <Kit>
        <VoiceRoomCard {...roomProps} people={people} speaking={speaking} />
      </Kit>,
    );
    const rows = within(screen.getByRole('list', { name: 'In Squad Up' })).getAllByRole('listitem');
    expect(rows.map((row) => row.getAttribute('data-room-person'))).toEqual(['u-dropbear', 'u-pri', 'u-aiko', 'me']);
    expect(within(rows[3]).getByText('alexk (you)')).toBeInTheDocument();
    expect(within(rows[0]).getByText('dropbear')).toBeInTheDocument();
    expect(rings()).toEqual([]);
    expect(screen.getByRole('button', { name: 'Join Squad Up' })).toBeInTheDocument();
    rerender(
      <Kit>
        <VoiceRoomCard {...roomProps} people={people} speaking={speaking} youAreHere />
      </Kit>,
    );
    expect(rings()).toEqual(['u-dropbear', 'me']);
    // Said to assistive technology too, on the speakers' rows only.
    expect(rows.map((row) => row.textContent?.endsWith(', talking'))).toEqual([true, false, false, true]);
    expect(screen.getByRole('button', { name: 'Squad Up, open the room' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Join Squad Up' })).toBeNull();
  });

  it("voice room: a person's marks in native's order (Live, mic off, headphones off); a moderator's mute is the same mic off", () => {
    const people = [
      { id: 'u-tomatillo', name: 'tomatillo', streaming: true, muted: true, deafened: true },
      { id: 'u-aiko', name: 'aiko', serverMuted: true, muted: true },
      { id: 'u-gracie', name: 'gracie' },
    ];
    render(
      <Kit>
        <VoiceRoomCard {...roomProps} people={people} youAreHere />
      </Kit>,
    );
    const [tomatillo, aiko, gracie] = within(screen.getByRole('list', { name: 'In Squad Up' })).getAllByRole('listitem');
    expect(within(tomatillo).getByText('Live')).toBeInTheDocument();
    expect(within(tomatillo).getAllByRole('img').map((icon) => icon.getAttribute('aria-label'))).toEqual(['Muted', 'Deafened']);
    const live = within(tomatillo).getByText('Live');
    const muted = within(tomatillo).getByRole('img', { name: 'Muted' });
    expect(live.compareDocumentPosition(muted) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    // A moderator's mute (with or without a self-mute) is one mic off, as native's.
    expect(within(aiko).getAllByRole('img').map((icon) => icon.getAttribute('aria-label'))).toEqual(['Muted']);
    expect(within(gracie).queryAllByRole('img')).toEqual([]);
  });

  it('voice room: a click joins when you may and are not here, otherwise only opens', async () => {
    const onJoin = vi.fn();
    const onOpen = vi.fn();
    const user = userEvent.setup();
    const { rerender } = render(
      <Kit>
        <VoiceRoomCard {...roomProps} people={[]} onJoin={onJoin} onOpen={onOpen} />
      </Kit>,
    );
    await user.click(screen.getByRole('button', { name: 'Join Squad Up' }));
    expect(onJoin).toHaveBeenCalledTimes(1);
    expect(onOpen).not.toHaveBeenCalled();
    rerender(
      <Kit>
        <VoiceRoomCard {...roomProps} people={[]} canJoin={false} onJoin={onJoin} onOpen={onOpen} />
      </Kit>,
    );
    await user.click(screen.getByRole('button', { name: "Squad Up, you can't join this room" }));
    expect(onOpen).toHaveBeenCalledTimes(1);
    expect(onJoin).toHaveBeenCalledTimes(1);
  });

  it('voice room: empty (no rows) and joining (a spinner, the row still pressable)', () => {
    render(
      <Kit>
        <VoiceRoomCard {...roomProps} name="AFK" people={[]} joining />
      </Kit>,
    );
    expect(screen.queryByRole('list')).toBeNull();
    expect(screen.getByRole('status', { name: 'Joining AFK' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Join AFK' })).not.toHaveAttribute('aria-busy');
  });

  it("voice card and user card: each person's avatar takes personColour(their id)", () => {
    const noop = () => undefined;
    const people = [
      { id: 'u-dropbear', name: 'dropbear' },
      { id: 'u-pri', name: 'pri' },
    ];
    render(
      <Kit>
        <VoiceRoomCard {...roomProps} people={people} />
        <UserCard name="alexk" colour={personColour('me')} online line={null} call={null} onSettings={noop} onProfile={noop} onSignOut={noop} />
      </Kit>,
    );
    expect(screen.getByText('DR')).toHaveStyle({ backgroundColor: personColour('u-dropbear') });
    expect(screen.getByText('PR')).toHaveStyle({ backgroundColor: personColour('u-pri') });
    expect(screen.getByText('AL')).toHaveStyle({ backgroundColor: personColour('me') });
  });

  it('user card: an idle you shows the away dot and says Idle', () => {
    render(
      <Kit>
        <UserCard name="alexk" online idle line={null} call={null} onSettings={() => undefined} onProfile={() => undefined} onSignOut={() => undefined} />
      </Kit>,
    );
    expect(screen.getByText('Idle')).toBeInTheDocument();
    expect(screen.getByRole('img', { name: 'alexk, away' })).toBeInTheDocument();
  });

  it('user card: status only, never a call control; the account menu always', async () => {
    const onSettings = vi.fn();
    const user = userEvent.setup();
    const card = (call: Parameters<typeof UserCard>[0]['call'], line: string | null = 'In Squad Up') => (
      <Kit>
        <UserCard name="alexk" online line={line} call={call} onSettings={onSettings} onProfile={() => undefined} onSignOut={() => undefined} />
      </Kit>
    );
    const { rerender } = render(card(null, 'keeping it chill'));
    expect(screen.getByText('keeping it chill')).toBeInTheDocument();
    expect(screen.getByRole('img', { name: 'alexk, online' })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Account menu' }));
    await user.click(await screen.findByRole('menuitem', { name: 'Settings' }));
    expect(onSettings).toHaveBeenCalled();
    const states: [Parameters<typeof UserCard>[0]['call'], string][] = [
      [{ mic: 'on', deafened: false }, 'Mic on'],
      [{ mic: 'muted', deafened: false }, 'Muted'],
      [{ mic: 'muted', deafened: true }, 'Deafened'],
      [{ mic: 'serverMuted', deafened: false }, 'Muted by a moderator'],
      [{ mic: 'blocked', deafened: false }, 'Listening only'],
      [{ mic: 'pushToTalk', deafened: false, keyLabel: 'V' }, 'Push to talk (V)'],
    ];
    for (const [call, text] of states) {
      rerender(card(call));
      expect(screen.getByText(text)).toBeInTheDocument();
      expect(screen.getByText('In Squad Up')).toBeInTheDocument();
      // The call controls live on the call bar: the card has only its account menu
      expect(screen.getAllByRole('button').map((b) => b.getAttribute('aria-label'))).toEqual(['Account menu']);
    }
  });

  it('user card state from the call bar model: server mute, a missing SPEAK, push-to-talk, deafened', () => {
    const model = (mic: Record<string, unknown>, deafened = false) =>
      ({ mic: { on: false, serverMuted: false, blocked: false, mode: 'toggle', keyLabel: null, ...mic }, deafened }) as never;
    expect(callFromModel(model({ on: true }))).toEqual({ mic: 'on', deafened: false, keyLabel: null });
    expect(callFromModel(model({})).mic).toBe('muted');
    expect(callFromModel(model({ serverMuted: true, blocked: true })).mic).toBe('serverMuted');
    expect(callFromModel(model({ blocked: true })).mic).toBe('blocked');
    expect(callFromModel(model({ mode: 'pushToTalkKey', keyLabel: 'V' }))).toEqual({ mic: 'pushToTalk', deafened: false, keyLabel: 'V' });
    expect(callState(callFromModel(model({ on: true }, true))).text).toBe('Deafened');
  });
});

describe('200 channels', () => {
  it('render without virtualising in a measured time (reported)', () => {
    const channels = Array.from({ length: 200 }, (_, i) => ({ id: `ch-${i}`, name: `channel-${i}`, unread: i % 7 === 0, mentions: i % 13, isPrivate: i % 11 === 0, announcement: false }));
    let duration = 0;
    render(
      <Kit>
        <Profiler id="channels" onRender={(_id, _phase, actual) => (duration = Math.max(duration, actual))}>
          <ChannelSection channels={channels} selectedId="ch-3" hrefFor={(id) => `#${id}`} state={loadController('success', false, () => undefined)} />
        </Profiler>
      </Kit>,
    );
    expect(screen.getAllByRole('link')).toHaveLength(200);
    console.warn(`[channels-perf] 200 channel rows: first commit ${duration.toFixed(1)} ms`);
    expect(duration).toBeLessThan(2000);
  });
});

describe('UserCard (connected)', () => {
  it('reads the profile and the call bar model: "In <room>" and the mic state', async () => {
    mocks.callBar = {
      place: { kind: 'channel', name: 'Squad Up', channelId: 'vc-squad', communityId: 'c-1' },
      mic: { on: false, tappable: true, blocked: false, serverMuted: false, mode: 'toggle', keyLabel: null, title: 'Unmute' },
      deafened: false,
      actions: {},
    };
    const queryClient = createTestQueryClient();
    const Hub = createTestHubWrapper({ queryClient, eventBus: createEventBus() });
    render(
      <Hub>
        <MemoryRouter>
          <Kit>
            <SignOutQuestionHost run={() => Promise.resolve()}>
              <UserCardConnected />
            </SignOutQuestionHost>
          </Kit>
        </MemoryRouter>
      </Hub>,
    );
    expect(await screen.findByText('alexk')).toBeInTheDocument();
    expect(screen.getByText('In Squad Up')).toBeInTheDocument();
    expect(screen.getByText('Muted')).toBeInTheDocument();
    mocks.callBar = null;
  });

  it('while joining it says "Joining <room>"; a moderator mute reads as such', async () => {
    mocks.callBar = {
      place: { kind: 'channel', name: 'Squad Up', channelId: 'vc-squad', communityId: 'c-1' },
      phase: 'connecting',
      mic: { on: false, tappable: false, blocked: false, serverMuted: true, mode: 'toggle', keyLabel: null, title: 'Server Muted' },
      deafened: false,
      actions: {},
    };
    const queryClient = createTestQueryClient();
    const Hub = createTestHubWrapper({ queryClient, eventBus: createEventBus() });
    render(
      <Hub>
        <MemoryRouter>
          <Kit>
            <SignOutQuestionHost run={() => Promise.resolve()}>
              <UserCardConnected />
            </SignOutQuestionHost>
          </Kit>
        </MemoryRouter>
      </Hub>,
    );
    expect(await screen.findByText('Joining Squad Up')).toBeInTheDocument();
    expect(screen.getByText('Muted by a moderator')).toBeInTheDocument();
    mocks.callBar = null;
  });
});

const OVERRIDES = `${BASE}/api/notifications/channel-overrides`;

/** The notification endpoints, with the levels as the server holds them and every request seen. */
function serveLevels({ levels = {} as Record<string, string>, defaultChannelLevel = 'mentions', list = true, failWrites = false } = {}) {
  const state = { levels: { ...levels } as Record<string, string>, requests: [] as string[] };
  server.use(
    http.get(`${BASE}/api/notifications/settings`, () => HttpResponse.json({ defaultChannelLevel })),
    http.get(OVERRIDES, () => {
      state.requests.push('LIST');
      return list
        ? HttpResponse.json(Object.entries(state.levels).map(([channelId, level]) => ({ channelId, level })))
        : new HttpResponse(null, { status: 404 });
    }),
    http.get(`${BASE}/api/notifications/channels/:channelId/override`, ({ params }) => {
      const id = params.channelId as string;
      state.requests.push(`GET ${id}`);
      return HttpResponse.json(state.levels[id] ? { channelId: id, level: state.levels[id] } : null);
    }),
    http.put(`${BASE}/api/notifications/channels/:channelId/override`, async ({ params, request }) => {
      const id = params.channelId as string;
      state.requests.push(`PUT ${id}`);
      if (failWrites) return HttpResponse.json({ message: 'nope' }, { status: 500 });
      state.levels[id] = ((await request.json()) as { level: string }).level;
      return HttpResponse.json({ channelId: id, level: state.levels[id] });
    }),
    http.delete(`${BASE}/api/notifications/channels/:channelId/override`, ({ params }) => {
      const id = params.channelId as string;
      state.requests.push(`DELETE ${id}`);
      delete state.levels[id];
      return new HttpResponse(null, { status: 200 });
    }),
  );
  return state;
}

const row = (name: string) => screen.findByRole('link', { name: new RegExp(`^${name}\\b`) });
const rightClick = (user: ReturnType<typeof userEvent.setup>, target: Element) => user.pointer({ keys: '[MouseRight]', target });
const radios = (menu: HTMLElement) =>
  within(menu)
    .getAllByRole('menuitemradio')
    .map((item) => [item.textContent, item.getAttribute('aria-checked')]);
/** The menu once the channel's level has been read (the levels are off until then). */
async function levelMenu(name: string) {
  const menu = await screen.findByRole('menu', { name: `${name} channel menu` });
  await waitFor(() => expect(within(menu).getByRole('menuitemradio', { name: 'Nothing' })).not.toHaveAttribute('aria-disabled'));
  return menu;
}

describe("a channel row's actions", () => {
  it("a right-click opens Mark as read and the levels, reading only that channel's level, and only then", async () => {
    serve();
    const levels = serveLevels();
    const { user } = renderLeft();
    const clipsRow = await row('clips');
    expect(levels.requests.filter((r) => r.startsWith('GET'))).toEqual([]);
    await rightClick(user, clipsRow);
    const menu = await levelMenu('clips');
    expect(within(menu).getByRole('menuitem', { name: 'Mark as read' })).not.toHaveAttribute('aria-disabled');
    expect(radios(menu)).toEqual([
      ['All messages', 'false'],
      ['Only @mentions', 'false'],
      ['Nothing', 'false'],
      ['Use default (Only @mentions)', 'true'],
    ]);
    expect(levels.requests.filter((r) => r.startsWith('GET'))).toEqual(['GET ch-clips']);
    // A right-click does not open the channel.
    expect(location).toBe('/community/c-1');
  });

  it('Mark as read is off for a channel with nothing new', async () => {
    serve();
    serveLevels();
    const { user } = renderLeft();
    await rightClick(user, await row('lfg'));
    const menu = await levelMenu('lfg');
    expect(within(menu).getByRole('menuitem', { name: 'Mark as read' })).toHaveAttribute('aria-disabled', 'true');
  });

  it.each([
    ['Shift+F10', '{Shift>}{F10}{/Shift}'],
    ['the Menu key', '{ContextMenu}'],
  ])('%s opens the menu; Escape closes it and focus is back on the row', async (_, keys) => {
    serve();
    serveLevels();
    const { user } = renderLeft('ch-clips');
    const lfgRow = await row('lfg');
    act(() => lfgRow.focus());
    await user.keyboard(keys);
    await levelMenu('lfg');
    await user.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('menu')).toBeNull());
    expect(lfgRow).toHaveFocus();
  });

  /** The newest message is `m-9`, and the read mark answers with `status`. */
  function serveMarkRead(status = 200) {
    const state = { limit: null as string | null, marks: [] as unknown[] };
    server.use(
      http.get(`${BASE}/api/messages/channel/ch-clips`, ({ request }) => {
        state.limit = new URL(request.url).searchParams.get('limit');
        return HttpResponse.json({ messages: [{ id: 'm-9' }] });
      }),
      http.post(`${BASE}/api/read-receipts/mark-read`, async ({ request }) => {
        state.marks.push(await request.json());
        return HttpResponse.json({}, { status });
      }),
    );
    return state;
  }

  it.each([
    ['unread messages', 4, 2],
    ['only mentions', 0, 2],
  ])('Mark as read (%s) sends the newest message as the read mark and clears the counts', async (_, unreadCount, mentionCount) => {
    serve({ counts: [{ channelId: 'ch-clips', communityId: 'c-1', unreadCount, mentionCount }] });
    serveLevels();
    const server_ = serveMarkRead();
    const { user } = renderLeft();
    await rightClick(user, await row('clips'));
    await user.click(await screen.findByRole('menuitem', { name: 'Mark as read' }));
    await waitFor(() => expect(server_.marks).toEqual([{ lastReadMessageId: 'm-9', channelId: 'ch-clips' }]));
    expect(server_.limit).toBe('1');
    expect(await screen.findByRole('link', { name: 'clips' })).toBeInTheDocument();
  });

  it('a read mark the server refuses says so and reads the counts again', async () => {
    serve();
    serveLevels();
    serveMarkRead(500);
    const { user } = renderLeft();
    await rightClick(user, await row('clips'));
    await user.click(await screen.findByRole('menuitem', { name: 'Mark as read' }));
    expect((await screen.findAllByText("Couldn't mark the channel as read")).length).toBeGreaterThan(0);
    expect(await screen.findByRole('link', { name: /2 mentions/ })).toBeInTheDocument();
  });

  it('Mark as read that cannot read the newest message says so and keeps the counts', async () => {
    serve();
    serveLevels();
    server.use(http.get(`${BASE}/api/messages/channel/ch-clips`, () => HttpResponse.json({ message: 'no' }, { status: 500 })));
    const { user } = renderLeft();
    await rightClick(user, await row('clips'));
    await user.click(await screen.findByRole('menuitem', { name: 'Mark as read' }));
    expect((await screen.findAllByText("Couldn't mark the channel as read")).length).toBeGreaterThan(0);
    expect(screen.getByRole('link', { name: /2 mentions/ })).toBeInTheDocument();
  });

  it('choosing a level saves it and dims the row; "Use default" removes it', async () => {
    serve();
    const levels = serveLevels();
    const { user } = renderLeft();
    await rightClick(user, await row('clips'));
    await user.click(within(await levelMenu('clips')).getByRole('menuitemradio', { name: 'Nothing' }));
    expect(await screen.findByRole('link', { name: /^clips.*muted$/ })).toBeInTheDocument();
    expect(levels.requests).toContain('PUT ch-clips');
    await waitFor(() => expect(screen.queryByRole('menu')).toBeNull());

    await rightClick(user, await row('clips'));
    const menu = await levelMenu('clips');
    await waitFor(() => expect(within(menu).getByRole('menuitemradio', { name: 'Nothing' })).toHaveAttribute('aria-checked', 'true'));
    await user.click(within(menu).getByRole('menuitemradio', { name: 'Use default' }));
    await waitFor(() => expect(screen.queryByRole('link', { name: /muted/ })).toBeNull());
    expect(levels.requests).toContain('DELETE ch-clips');
  });

  it('a refused level says so, and the row is not dimmed', async () => {
    serve();
    serveLevels({ failWrites: true });
    const { user } = renderLeft();
    await rightClick(user, await row('clips'));
    await user.click(within(await levelMenu('clips')).getByRole('menuitemradio', { name: 'Nothing' }));
    expect((await screen.findAllByText("Couldn't change the notification level")).length).toBeGreaterThan(0);
    expect(screen.queryByRole('link', { name: /muted/ })).toBeNull();
  });

  it('on a touch-first device a long press opens the same actions as a sheet, and does not open the channel', async () => {
    mocks.touch = true;
    serve();
    const levels = serveLevels();
    const { user } = renderLeft();
    const clipsRow = await row('clips');
    fireEvent.pointerDown(clipsRow, { pointerType: 'touch', clientX: 10, clientY: 10 });
    const sheet = await screen.findByRole('dialog', { name: '#clips' });
    fireEvent.pointerUp(clipsRow, { pointerType: 'touch', clientX: 10, clientY: 10 });
    fireEvent.click(clipsRow);
    expect(location).toBe('/community/c-1');
    expect(within(sheet).getByRole('button', { name: 'Mark as read' })).toBeEnabled();
    const nothing = within(sheet).getByRole('button', { name: 'Nothing' });
    await waitFor(() => expect(nothing).toBeEnabled());
    expect(within(sheet).getByRole('button', { name: 'Use default (Only @mentions), selected' })).toBeInTheDocument();
    await user.click(nothing);
    await waitFor(() => expect(levels.requests).toContain('PUT ch-clips'));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  });
});

describe('muted channels', () => {
  const counts = [
    { channelId: 'ch-clips', communityId: 'c-1', unreadCount: 4, mentionCount: 2 },
    { channelId: 'ch-lfg', communityId: 'c-1', unreadCount: 3, mentionCount: 0 },
  ];

  it('are dimmed and not bold; a mention still shows its badge; one request for them all', async () => {
    serve({ counts });
    const levels = serveLevels({ levels: { 'ch-clips': 'none', 'ch-lfg': 'none' } });
    renderLeft();
    expect(await screen.findByRole('link', { name: 'clips, 2 mentions, muted' })).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'lfg, muted' })).toBeInTheDocument();
    expect(weight(line('lfg'))).toBe(weight(line('general')));
    expect(getComputedStyle(line('lfg')).color).not.toBe(getComputedStyle(line('general')).color);
    expect(screen.getByText('2')).toBeInTheDocument();
    expect(levels.requests).toEqual(['LIST']);
  });

  it('a default level of Nothing mutes every channel without an override', async () => {
    serve({ counts });
    serveLevels({ levels: { 'ch-clips': 'all' }, defaultChannelLevel: 'none' });
    renderLeft();
    expect(await screen.findByRole('link', { name: 'lfg, muted' })).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'clips, unread, 2 mentions' })).toBeInTheDocument();
  });

  it('on a server without the list, nothing is dimmed and no channel is asked for one by one', async () => {
    serve({ counts });
    const levels = serveLevels({ levels: { 'ch-lfg': 'none' }, list: false });
    renderLeft();
    await screen.findByRole('link', { name: 'lfg, unread' });
    await waitFor(() => expect(levels.requests).toEqual(['LIST']));
    expect(screen.queryByRole('link', { name: /muted/ })).toBeNull();
  });
});
