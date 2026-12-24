/**
 * Leaving a room's screen while its stage is still loading (#1590): the room must not show once the URL has moved on.
 * The room's lazy chunk and the next screen's module are held back, then let through in that order.
 */
import React, { useMemo, type ComponentType } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, screen } from '@testing-library/react';
import { useLocation, useNavigate, type NavigateFunction } from 'react-router-dom';
import { VoiceProvider } from '../../../contexts/VoiceProvider';
import { BottomChromeProvider } from '../../../contexts/BottomChromeContext';
import { IncomingCallProvider } from '../../../contexts/IncomingCallContext';
import { RoomContext } from '../../../contexts/RoomContextDef';
import { chooseShell } from '../../../shell/chooseShell';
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

/** Holds the room's chunk back until the test lets it through. */
const roomChunk = vi.hoisted(() => {
  let arrive!: () => void;
  const arrived = new Promise<void>((resolve) => {
    arrive = resolve;
  });
  return { arrived, arrive };
});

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
  await roomChunk.arrived;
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

let go: NavigateFunction;

function Harness({ routes }: { routes: LoungeRoute[] }): React.JSX.Element {
  const { pathname } = useLocation();
  go = useNavigate();
  const choice = useMemo(
    () => chooseShell({ pathname, routes })!,
    [pathname, routes],
  );
  return <LoungeRoot choice={choice} />;
}

function renderChannel(centre: ComponentType<LoungeScreenProps>, more: LoungeRoute[] = []) {
  const route: LoungeRoute = { path: PATH, load: async () => ({ default: descriptorWith(centre) }) };
  const routes = [route, ...more, ...LOUNGE_ROUTES];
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

describe('leaving a room while its stage loads', () => {
  it('never shows the room once the URL has moved on', async () => {
    noteVoiceChannels(['ch-1']);
    let homeArrives!: () => void;
    const home: LoungeRoute = {
      path: '/fx/home',
      load: () =>
        new Promise((resolve) => {
          homeArrives = () =>
            resolve({ default: { ...channelScreen.chat, Centre: () => <p>the home</p>, right: null } });
        }),
    };
    renderChannel(ChatStub, [home]);
    // The room's screen is up, its stage still loading.
    expect(await screen.findByText('the dock')).toBeInTheDocument();
    expect(screen.queryByText('the room')).toBeNull();

    await act(async () => go('/fx/home'));
    await act(async () => {
      roomChunk.arrive();
      await roomChunk.arrived;
    });
    await act(async () => new Promise((resolve) => setTimeout(resolve, 50)));

    expect(screen.queryByText('the room')).toBeNull();
    expect(mounts.room).toBe(0);

    // Back to the room before the next screen arrived: it shows after all.
    await act(async () => go(URL));
    expect(await screen.findByText('the room')).toBeInTheDocument();

    // A room already on screen stays until the next screen is in, as any screen does.
    await act(async () => go('/fx/home'));
    expect(screen.getByText('the room')).toBeInTheDocument();
    await act(async () => homeArrives());
    expect(await screen.findByText('the home')).toBeInTheDocument();
  });
});
