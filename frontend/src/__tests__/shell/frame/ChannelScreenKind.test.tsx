/**
 * A channel route's kind (`ChannelScreen`): the frame renders a voice channel's room or a text channel's chat on the
 * same path, through the same `threeIslands` frame, so the dock and the left island are never remounted when the kind
 * changes. Before the channel list is in, the chat's loading rows show; a voice id the shell has already seen
 * (`voiceChannelMemory`) makes the first render the room.
 *
 * Real: the descriptor from `ChannelChatScreen` (its `useKind`, chat and stage), the frame, the kit. Fake: the
 * community's channel list, the pieces (mount counters), the room's lazy module and the chat fixture's data.
 */
import React, { useMemo, type ComponentType } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, screen } from '@testing-library/react';
import { useLocation } from 'react-router-dom';
import { VoiceProvider } from '../../../contexts/VoiceProvider';
import { BottomChromeProvider } from '../../../contexts/BottomChromeContext';
import { IncomingCallProvider } from '../../../contexts/IncomingCallContext';
import { RoomContext } from '../../../contexts/RoomContextDef';
import { chooseShell } from '../../../shell/chooseShell';
import { useWidthRange } from '../../../kit';
import { LOUNGE_ROUTES, type LoungeRoute } from '../../../shell/loungeRoutes';
import type { ChannelScreen, LoungeScreenProps } from '../../../shell/lounge/screen';
import LoungeRoot from '../../../shell/lounge/LoungeRoot';
import channelScreen from '../../../shell/lounge/screens/ChannelChatScreen';
import { forgetVoiceChannels, noteVoiceChannels } from '../../../shell/voiceChannelMemory';
import { matches, WIDTH } from '../../kit/layout/matchMedia';
import { renderWithProviders } from '../../test-utils';

vi.mock('../../../hooks/useAppearance', () => ({
  useAppearance: () => ({ baseColor: '#0d9488', mode: 'light', intensity: 'vibrant', newDesign: true }),
}));

/** Mounts of the shell's pieces: a kind change must keep them. */
const pieces = vi.hoisted(() => ({ dock: 0, left: 0 }));
/** Mounts of the two centres: the room is the same subtree across a width change, and the chat never renders first. */
const mounts = vi.hoisted(() => ({ chat: 0, room: 0 }));
vi.mock('../../../shell/lounge/pieces/ShellDock', async () => {
  const { useEffect: useMountEffect } = await import('react');
  return {
    ShellDockConnected: () => {
      useMountEffect(() => {
        pieces.dock += 1;
      }, []);
      return <div>the dock</div>;
    },
  };
});
vi.mock('../../../shell/lounge/pieces/community/CommunityLeft', async () => {
  const { useEffect: useMountEffect } = await import('react');
  return {
    CommunityLeft: () => {
      useMountEffect(() => {
        pieces.left += 1;
      }, []);
      return <p>channels and rooms</p>;
    },
  };
});
vi.mock('../../../shell/lounge/pieces/community/UserCard', () => ({ UserCardConnected: () => null }));
vi.mock('../../../shell/lounge/pieces/AllCommunitiesSheet', () => ({ AllCommunitiesSheetConnected: () => null }));
vi.mock('../../../shell/lounge/pieces/signOutConfirm', () => ({
  SignOutConfirmHost: ({ children }: { children: React.ReactNode }) => <>{children}</>,
}));
vi.mock('../../../shell/lounge/frame/LoungeShortcuts', () => ({ LoungeShortcuts: () => null }));
vi.mock('../../../data/callSlot', () => ({ useCallSlotShown: () => false }));
// The room's own chunk: the descriptor loads it lazily (the same module path the shell preloads).
vi.mock('../../../shell/lounge/screens/room/VoiceRoom', async () => {
  const { useEffect: useMountEffect } = await import('react');
  const VoiceRoom = () => {
    useMountEffect(() => {
      mounts.room += 1;
    }, []);
    return <p>the room</p>;
  };
  return { default: VoiceRoom };
});

/** The community's channel list, as the data layer would report it (mutable: a test changes it and re-renders). */
const channels = vi.hoisted(() => ({
  status: 'pending' as 'pending' | 'error' | 'success',
  all: undefined as Array<{ id: string; name: string; type: string }> | undefined,
}));
vi.mock('../../../data/channels', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../../../data/channels')>()),
  useCommunityChannels: () => ({
    all: channels.all,
    text: [],
    voice: [],
    status: channels.status,
    isLoading: channels.status === 'pending',
    error: null,
    refetch: () => undefined,
  }),
}));

const ALL: LoungeRoute['widths'] = ['phone', 'compact', 'wide'];
const PATH = '/fx/channel/:communityId/:channelId';
const URL = '/fx/channel/c-1/ch-1';

/** A wide viewport: the kit's queries get the width, the OS/touch ones a mouse-and-keyboard device. */
function viewport(width: number): void {
  const evaluate = (query: string): boolean => {
    // The OS, touch and install queries are a plain desktop browser's; only the kit's width queries follow the width.
    if (query.includes('pointer') || query.includes('hover') || query.includes('prefers-')) return false;
    try {
      return matches(query, width);
    } catch {
      return false;
    }
  };
  window.matchMedia = ((query: string) => ({
    matches: evaluate(query),
    media: query,
    onchange: null,
    addEventListener: () => undefined,
    removeEventListener: () => undefined,
    addListener: () => undefined,
    removeListener: () => undefined,
    dispatchEvent: () => true,
  })) as unknown as typeof window.matchMedia;
}
const originalMatchMedia = window.matchMedia;

/** The real descriptor, with the chat's centre swapped for a stub and no members island (each has its own tests). */
function descriptorWith(centre: ComponentType<LoungeScreenProps>): ChannelScreen {
  return { ...channelScreen, chat: { ...channelScreen.chat, Centre: centre, right: null } };
}

const ChatStub = () => {
  React.useEffect(() => {
    mounts.chat += 1;
  }, []);
  return <p>the chat</p>;
};

function Harness({ routes }: { routes: LoungeRoute[] }): React.JSX.Element {
  const { pathname } = useLocation();
  const width = useWidthRange();
  const choice = useMemo(
    () => chooseShell({ pathname, enabled: true, width, routes }),
    [pathname, routes, width],
  );
  return choice.kind === 'lounge' ? <LoungeRoot choice={choice} /> : <div>classic</div>;
}

function renderChannel(centre: ComponentType<LoungeScreenProps>) {
  const route: LoungeRoute = { path: PATH, widths: ALL, load: async () => ({ default: descriptorWith(centre) }) };
  const routes = [route, ...LOUNGE_ROUTES];
  viewport(WIDTH.wide);
  const view = renderWithProviders(
    <BottomChromeProvider>
      <VoiceProvider>
        <RoomContext.Provider value={{ room: null, setRoom: () => undefined, getRoom: () => null }}>
          <IncomingCallProvider>
            <Harness routes={routes} />
          </IncomingCallProvider>
        </RoomContext.Provider>
      </VoiceProvider>
    </BottomChromeProvider>,
    { routerProps: { initialEntries: [URL] } },
  );
  const rerender = () =>
    view.rerender(
      <BottomChromeProvider>
        <VoiceProvider>
          <RoomContext.Provider value={{ room: null, setRoom: () => undefined, getRoom: () => null }}>
            <IncomingCallProvider>
              <Harness routes={routes} />
            </IncomingCallProvider>
          </RoomContext.Provider>
        </VoiceProvider>
      </BottomChromeProvider>,
    );
  return { ...view, rerender };
}

beforeEach(() => {
  pieces.dock = 0;
  pieces.left = 0;
  mounts.chat = 0;
  mounts.room = 0;
  channels.status = 'pending';
  channels.all = undefined;
  forgetVoiceChannels();
});

afterEach(() => {
  window.matchMedia = originalMatchMedia;
  forgetVoiceChannels();
});

describe('a channel route on the frame', () => {
  it('keeps the dock and the left island mounted across a text chat → a room → a text chat', async () => {
    channels.status = 'success';
    channels.all = [{ id: 'ch-1', name: 'general', type: 'TEXT' }];
    const view = renderChannel(ChatStub);
    expect(await screen.findByText('the chat')).toBeInTheDocument();

    channels.all = [{ id: 'ch-1', name: 'Squad Up', type: 'VOICE' }];
    await act(async () => view.rerender());
    expect(await screen.findByText('the room')).toBeInTheDocument();

    channels.all = [{ id: 'ch-1', name: 'general', type: 'TEXT' }];
    await act(async () => view.rerender());
    expect(await screen.findByText('the chat')).toBeInTheDocument();

    expect(pieces).toEqual({ dock: 1, left: 1 });
  });

  it("shows the chat's loading rows until the list says the channel is a room, then the room, without remounting", async () => {
    // The real chat centre: its pending face is the loading rows.
    const view = renderChannel(channelScreen.chat.Centre!);
    expect(await screen.findByText('Loading messages')).toBeInTheDocument();

    channels.status = 'success';
    channels.all = [{ id: 'ch-1', name: 'Squad Up', type: 'VOICE' }];
    await act(async () => view.rerender());
    expect(await screen.findByText('the room')).toBeInTheDocument();
    expect(screen.queryByText('Loading messages')).toBeNull();

    expect(pieces).toEqual({ dock: 1, left: 1 });
  });

  it('shows a room the shell remembers on the first render, before the list is in', async () => {
    noteVoiceChannels(['ch-1']);
    renderChannel(ChatStub);

    expect(await screen.findByText('the room')).toBeInTheDocument();
    expect(screen.queryByText('the chat')).toBeNull();
    // The chat never rendered, not even for the one commit before a probe reported the kind.
    expect(mounts).toEqual({ chat: 0, room: 1 });
    expect(pieces).toEqual({ dock: 1, left: 1 });
  });

  it('keeps the room mounted when the shell width changes on the stage', async () => {
    noteVoiceChannels(['ch-1']);
    const view = renderChannel(ChatStub);
    expect(await screen.findByText('the room')).toBeInTheDocument();
    expect(mounts).toEqual({ chat: 0, room: 1 });

    // A new choice object for the same channel: the reported kind still holds, so the room is not remounted.
    viewport(WIDTH.compact);
    await act(async () => view.rerender());
    expect(screen.getByText('the room')).toBeInTheDocument();
    expect(mounts).toEqual({ chat: 0, room: 1 });
  });

  it('a room → a text chat → the room remounts the room once, never leaving the frame', async () => {
    noteVoiceChannels(['ch-1']);
    channels.status = 'success';
    channels.all = [{ id: 'ch-1', name: 'Squad Up', type: 'VOICE' }];
    const view = renderChannel(ChatStub);
    expect(await screen.findByText('the room')).toBeInTheDocument();
    expect(mounts).toEqual({ chat: 0, room: 1 });

    channels.all = [{ id: 'ch-1', name: 'general', type: 'TEXT' }];
    await act(async () => view.rerender());
    expect(await screen.findByText('the chat')).toBeInTheDocument();
    expect(mounts).toEqual({ chat: 1, room: 1 });

    channels.all = [{ id: 'ch-1', name: 'Squad Up', type: 'VOICE' }];
    await act(async () => view.rerender());
    expect(await screen.findByText('the room')).toBeInTheDocument();
    expect(mounts).toEqual({ chat: 1, room: 2 });
    expect(pieces).toEqual({ dock: 1, left: 1 });
  });
});
