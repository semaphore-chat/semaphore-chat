/**
 * The frame's `settings` and `stage` templates (#848 C4, S1): the shell's pieces around a settings screen (the dock,
 * the user's card, the call bar at the nav island's foot, the footer slot, a phone's Back) and around a room (the
 * stage in the three islands' centre at compact and wide, the full stage on a phone without the dock bar, and
 * without the call bar while the room is the call you are in). The pieces are stand-ins with mount counters (each
 * has its own tests).
 */
import { VoiceProvider } from '../../../contexts/VoiceProvider';
import React, { createContext, useContext, useLayoutEffect, useState } from 'react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { act, screen } from '@testing-library/react';
import { createPortal } from 'react-dom';
import { useLocation } from 'react-router-dom';
import { KitProvider, StageLayout } from '../../../kit';
import { ThreeIslandsFrame } from '../../../shell/lounge/frame/ThreeIslandsFrame';
import { SettingsFrame } from '../../../shell/lounge/frame/SettingsFrame';
import {
  useSettingsChrome,
  useSettingsFooter,
  useStageCallControls,
  type LoungeScreenProps,
  type SettingsScreen,
  type StageScreen,
  type ThreeIslandsScreen,
} from '../../../shell/lounge/screen';
import { mockViewport, WIDTH } from '../../kit/layout/matchMedia';
import { renderWithProviders } from '../../test-utils';

const mounts = vi.hoisted(() => ({ dock: 0, left: 0, call: 0, members: 0 }));
const call = vi.hoisted(() => ({ shown: true }));

vi.mock('../../../shell/lounge/pieces/ShellDock', async () => {
  const { useEffect: useMountEffect } = await import('react');
  return {
    ShellDockConnected: ({ current }: { current: { kind: string; id?: string } | null }) => {
      useMountEffect(() => {
        mounts.dock += 1;
      }, []);
      return <div data-testid="dock">{current === null ? 'dock, nothing current' : `dock, ${current.kind} ${current.id ?? ''}`}</div>;
    },
  };
});
vi.mock('../../../shell/lounge/pieces/community/CommunityLeft', async () => {
  const { useEffect: useMountEffect } = await import('react');
  return {
    CommunityLeft: () => {
      useMountEffect(() => {
        mounts.left += 1;
      }, []);
      return <p>channels and rooms</p>;
    },
  };
});
vi.mock('../../../shell/lounge/pieces/MembersIsland', async () => {
  const { useEffect: useMountEffect } = await import('react');
  return {
    MembersIslandConnected: () => {
      useMountEffect(() => {
        mounts.members += 1;
      }, []);
      return <p>the members</p>;
    },
  };
});
vi.mock('../../../shell/lounge/pieces/call/ShellCall', async () => {
  const { useEffect: useMountEffect } = await import('react');
  return {
    ShellCall: () => {
      useMountEffect(() => {
        mounts.call += 1;
      }, []);
      return <button type="button">Deafen</button>;
    },
  };
});
vi.mock('../../../shell/lounge/pieces/call/VoiceDebugHost', () => ({
  VoiceDebugHost: () => <div data-testid="voice-debug-host" />,
}));
vi.mock('../../../shell/lounge/pieces/community/UserCard', () => ({ UserCardConnected: () => <p>your card</p> }));
vi.mock('../../../shell/lounge/pieces/AllCommunitiesSheet', () => ({ AllCommunitiesSheetConnected: () => null }));
vi.mock('../../../shell/lounge/pieces/signOutConfirm', () => ({
  SignOutConfirmHost: ({ children }: { children: React.ReactNode }) => <>{children}</>,
}));
const shortcuts = vi.hoisted(() => ({ props: [] as { communityId: string | null; channelId: string | null }[] }));
vi.mock('../../../shell/lounge/frame/LoungeShortcuts', () => ({
  LoungeShortcuts: (props: { communityId: string | null; channelId: string | null }) => {
    shortcuts.props.push(props);
    return null;
  },
}));
vi.mock('../../../data/callSlot', () => ({ useCallSlotShown: () => call.shown }));

function Where(): React.JSX.Element {
  return <p data-testid="where">{useLocation().pathname}</p>;
}

const wrap = (node: React.ReactNode) => (
  <VoiceProvider>
  <KitProvider base="#8E75FF" mode="dark" intensity="minimal">
    {node}
    <Where />
  </KitProvider>
  </VoiceProvider>
);

beforeEach(() => {
  mounts.dock = 0;
  mounts.left = 0;
  mounts.call = 0;
  mounts.members = 0;
  call.shown = true;
  shortcuts.props.length = 0;
});

// --- settings -------------------------------------------------------------------

function Portal({ target, children }: { target: HTMLElement; children: React.ReactNode }): React.ReactNode {
  return createPortal(children, target);
}

/** Footer control from outside the section. */
const footerControl = vi.hoisted(() => ({ set: null as null | ((dirty: boolean) => void) }));

function Section({ params }: LoungeScreenProps): React.JSX.Element {
  const [dirty, setDirty] = useState(false);
  footerControl.set = setDirty;
  const footer = useSettingsFooter(dirty ? <span>1 unsaved change</span> : null);
  return (
    <>
      <h2>{`Section ${params.section ?? 'none'}`}</h2>
      {footer}
    </>
  );
}

const settingsScreen = (phonePane: 'nav' | 'content', place: 'none' | 'community' = 'none'): SettingsScreen => ({
  template: 'settings',
  place,
  phonePane,
  Nav: () => <a href="#/fx/settings/roles">Roles</a>,
  Content: Section,
  phoneBackTo: () => '/fx/settings',
  useTitle: () => 'Settings',
});

const settingsFrame = (screenDescriptor: SettingsScreen, params: Record<string, string> = { section: 'roles' }) => (
  <SettingsFrame
    screen={screenDescriptor}
    params={params}
    resetKey={`/fx/settings/${params.section ?? ''}`}
    title="Settings"
  />
);

function renderSettings(screenDescriptor: SettingsScreen, params: Record<string, string> = { section: 'roles' }) {
  return renderWithProviders(wrap(settingsFrame(screenDescriptor, params)), {
    routerProps: { initialEntries: ['/fx/settings/roles'] },
  });
}

describe('SettingsFrame', () => {
  it.each([
    ['wide', WIDTH.wide],
    ['compact', WIDTH.compact],
  ])('at %s: the dock above the nav, the user card at its foot, the section in the main, the call bar in the left column', (_name, width) => {
    mockViewport(width);
    renderSettings(settingsScreen('content'));
    const nav = screen.getByRole('navigation', { name: 'Settings sections' });
    expect(nav).toHaveTextContent('Settings');
    expect(nav).toHaveTextContent('your card');
    expect(screen.getByRole('main', { name: 'Settings' })).toHaveTextContent('Section roles');
    expect(screen.getByTestId('dock')).toHaveTextContent('dock, nothing current');
    const bar = screen.getByRole('button', { name: 'Deafen' });
    expect(bar.closest('[data-slot="call-bar"]')).not.toBeNull();
    // The call bar sits in the left column, under the nav island: after it, before the content.
    expect(nav.compareDocumentPosition(bar) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(bar.compareDocumentPosition(screen.getByRole('main')) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  });

  it("a community's settings name their community in the dock", () => {
    mockViewport(WIDTH.wide);
    renderSettings(settingsScreen('content', 'community'), { section: 'roles', communityId: 'c-1' });
    expect(screen.getByTestId('dock')).toHaveTextContent('dock, community c-1');
  });

  it('out of a call there is no call bar', () => {
    mockViewport(WIDTH.wide);
    call.shown = false;
    renderSettings(settingsScreen('content'));
    expect(screen.queryByRole('button', { name: 'Deafen' })).toBeNull();
    expect(document.querySelector('[data-slot="call-bar"]')).toBeNull();
  });

  it('on a phone: no dock bar and no card, but the call bar stays; the section has Back to the list', async () => {
    mockViewport(WIDTH.phone);
    const { user } = renderSettings(settingsScreen('content'));
    expect(screen.queryByTestId('dock')).toBeNull();
    expect(screen.queryByText('your card')).toBeNull();
    expect(screen.getByRole('button', { name: 'Deafen' })).toBeInTheDocument();
    expect(screen.getByRole('main', { name: 'Settings' })).toHaveTextContent('Section roles');
    await user.click(screen.getByRole('button', { name: 'Back' }));
    expect(screen.getByTestId('where')).toHaveTextContent('/fx/settings');
  });

  it('on a phone the list path shows the list as the main, with the call bar', () => {
    mockViewport(WIDTH.phone);
    renderSettings(settingsScreen('nav'));
    expect(screen.getByRole('main')).toHaveTextContent('Roles');
    expect(screen.getByRole('button', { name: 'Deafen' })).toBeInTheDocument();
  });

  it('a section pins its bar to the content island and takes it away', () => {
    mockViewport(WIDTH.wide);
    renderSettings(settingsScreen('content'));
    expect(document.querySelector('[data-slot="footer"]')).toBeNull();
    act(() => footerControl.set!(true));
    const footer = document.querySelector('[data-slot="footer"]');
    expect(footer).toHaveTextContent('1 unsaved change');
    expect(screen.getByRole('main')).toContainElement(footer as HTMLElement);
    act(() => footerControl.set!(false));
    expect(document.querySelector('[data-slot="footer"]')).toBeNull();
  });

  it("a section that never gives its footer back doesn't leak it to the next section or the next screen", () => {
    mockViewport(WIDTH.wide);
    // Asks for the slot and drops the call that gives it back; its content stays in its own tree.
    function Careless({ params }: LoungeScreenProps): React.JSX.Element {
      const { showFooter, footerTarget } = useSettingsChrome();
      useLayoutEffect(() => {
        showFooter();
      }, [showFooter]);
      return (
        <>
          <h2>{`Section ${params.section}`}</h2>
          {params.section === 'a' && footerTarget !== null && <Portal target={footerTarget}>unsaved in a</Portal>}
        </>
      );
    }
    const careless: SettingsScreen = { ...settingsScreen('content'), Content: Careless };
    const { rerender } = renderWithProviders(wrap(settingsFrame(careless, { section: 'a' })));
    expect(document.querySelector('[data-slot="footer"]')).toHaveTextContent('unsaved in a');
    // The next section of the same screen: the content stays mounted, its old ask is for the old path.
    rerender(wrap(settingsFrame(careless, { section: 'b' })));
    expect(screen.getByRole('heading', { name: 'Section b' })).toBeInTheDocument();
    expect(screen.queryByText('unsaved in a')).toBeNull();
    // Another settings screen (another Content): nothing of the careless section's.
    rerender(wrap(settingsFrame(settingsScreen('content'), { section: 'roles' })));
    expect(screen.getByRole('heading', { name: 'Section roles' })).toBeInTheDocument();
    expect(document.querySelector('[data-slot="footer"]')).toBeNull();
  });

  it("a footer reads a context the section provides (it is portalled from the section's tree)", () => {
    mockViewport(WIDTH.wide);
    const Draft = createContext('no draft');
    function DraftCount(): React.JSX.Element {
      return <span>{useContext(Draft)}</span>;
    }
    function WithContext(): React.JSX.Element {
      const footer = useSettingsFooter(<DraftCount />);
      return (
        <Draft value="2 unsaved changes">
          <h2>Roles</h2>
          {footer}
        </Draft>
      );
    }
    renderSettings({ ...settingsScreen('content'), Content: WithContext });
    const footer = document.querySelector('[data-slot="footer"]');
    expect(footer).toHaveTextContent('2 unsaved changes');
    expect(screen.getByRole('main')).toContainElement(footer as HTMLElement);
  });
});

// --- stage ------------------------------------------------------------------------

const shows = vi.hoisted(() => ({ value: true }));

/** The room's call controls: registered with the frame while mounted. */
function RoomControls(): React.JSX.Element {
  useStageCallControls();
  return <button type="button">Leave</button>;
}

function Room(): React.JSX.Element {
  return (
    <StageLayout
      inIsland
      stageLabel="Squad Up"
      header={<h1>Squad Up</h1>}
      stage={<p>the shares</p>}
      controls={<RoomControls />}
    />
  );
}

const stageScreen: StageScreen = {
  template: 'stage',
  place: 'community',
  Stage: Room,
  useShowsCall: () => shows.value,
  useTitle: () => 'Squad Up',
};

const chatScreen: ThreeIslandsScreen = {
  template: 'threeIslands',
  place: 'community',
  phonePane: 'centre',
  Centre: () => <h1>general</h1>,
  right: 'members',
  useTitle: () => 'general',
};

const frame = (
  screenDescriptor: ThreeIslandsScreen | StageScreen,
  showsCall: boolean,
  channelId = 'vc-1',
  title: string | null = screenDescriptor.template === 'stage' ? 'Squad Up' : 'general',
) => (
  <ThreeIslandsFrame
    screen={screenDescriptor}
    params={{ communityId: 'c-1', channelId }}
    resetKey={`/c/${channelId}`}
    title={title}
    showsCall={showsCall}
  />
);

describe('ThreeIslandsFrame: the stage template', () => {
  beforeEach(() => {
    shows.value = true;
  });

  it.each([
    ['wide', WIDTH.wide],
    ['compact', WIDTH.compact],
  ])('at %s the room is the centre beside the community, with the dock and the call bar, and no members', (_name, width) => {
    mockViewport(width);
    // A room you are not in: the call bar stays beside it.
    renderWithProviders(wrap(frame(stageScreen, false)));
    const main = screen.getByRole('main', { name: 'Squad Up' });
    expect(screen.getAllByRole('main')).toHaveLength(1);
    expect(main).toHaveTextContent('the shares');
    expect(main).toContainElement(screen.getByRole('button', { name: 'Leave' }));
    expect(screen.getByRole('navigation', { name: 'Community' })).toHaveTextContent('channels and rooms');
    expect(screen.getByTestId('dock')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Deafen' })).toBeInTheDocument();
    expect(screen.queryByRole('complementary')).toBeNull();
    expect(screen.queryByText('the members')).toBeNull();
  });

  it.each([
    ['wide', WIDTH.wide],
    ['compact', WIDTH.compact],
  ])('at %s, a channel and a room share the frame: the dock, the left island and the call bar stay mounted', (_name, width) => {
    mockViewport(width);
    const { rerender } = renderWithProviders(wrap(frame(chatScreen, false, 'ch-1')));
    expect(screen.getByRole('heading', { name: 'general' })).toBeInTheDocument();
    const nav = screen.getByRole('navigation', { name: 'Community' });
    // Another room (not your call): the call bar stays.
    rerender(wrap(frame(stageScreen, false)));
    expect(screen.getByRole('heading', { name: 'Squad Up' })).toBeInTheDocument();
    expect(screen.getByRole('navigation', { name: 'Community' })).toBe(nav);
    rerender(wrap(frame(chatScreen, false, 'ch-1')));
    expect(screen.getByRole('heading', { name: 'general' })).toBeInTheDocument();
    expect(mounts).toMatchObject({ dock: 1, left: 1, call: 1 });
  });

  it('on a phone it is the full stage: no dock bar, and no call bar while it is the call you are in', () => {
    mockViewport(WIDTH.phone);
    renderWithProviders(wrap(frame(stageScreen, true)));
    expect(screen.getByRole('main', { name: 'Squad Up' })).toHaveTextContent('the shares');
    expect(screen.getAllByRole('main')).toHaveLength(1);
    expect(screen.queryByTestId('dock')).toBeNull();
    expect(screen.queryByRole('button', { name: 'Deafen' })).toBeNull();
    // The room's own controls are the call's.
    expect(screen.getByRole('button', { name: 'Leave' })).toBeInTheDocument();
  });

  it('on a phone, a room that is not your call keeps the call bar (your call is elsewhere)', () => {
    mockViewport(WIDTH.phone);
    renderWithProviders(wrap(frame(stageScreen, false)));
    expect(screen.queryByTestId('dock')).toBeNull();
    expect(screen.getByRole('button', { name: 'Deafen' })).toBeInTheDocument();
  });

  it('on a phone a chat keeps its dock bar and call bar (the stage rule is the stage only)', () => {
    mockViewport(WIDTH.phone);
    renderWithProviders(wrap(frame(chatScreen, true, 'ch-1')));
    expect(screen.getByTestId('dock')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Deafen' })).toBeInTheDocument();
  });

  it.each([
    ['wide', WIDTH.wide],
    ['compact', WIDTH.compact],
    ['phone', WIDTH.phone],
  ])("at %s, a conversation showing its call inline (a DM call): its controls replace the call bar, and hiding the call brings it back", (_name, width) => {
    mockViewport(width);
    const inline = { shown: true };
    const dmScreen: ThreeIslandsScreen = {
      ...chatScreen,
      right: null,
      Centre: () => (
        <>
          <h1>aiko</h1>
          {inline.shown && <RoomControls />}
        </>
      ),
      useTitle: () => 'aiko',
    };
    const { rerender } = renderWithProviders(wrap(frame(dmScreen, false, 'ch-1', 'aiko')));
    expect(screen.getByRole('button', { name: 'Leave' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Deafen' })).toBeNull();
    expect(document.querySelector('[data-slot="call-bar"]')).toBeNull();

    // Hidden: the call's controls no longer stand in for the bar.
    inline.shown = false;
    rerender(wrap(frame({ ...dmScreen }, false, 'ch-1', 'aiko')));
    expect(screen.getByRole('button', { name: 'Deafen' })).toBeInTheDocument();
  });

  it.each([
    ['wide', WIDTH.wide],
    ['compact', WIDTH.compact],
    ['phone', WIDTH.phone],
  ])("at %s, your call's room with its controls mounted: they replace the call bar", (_name, width) => {
    mockViewport(width);
    renderWithProviders(wrap(frame(stageScreen, true)));
    expect(screen.getByRole('button', { name: 'Leave' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Deafen' })).toBeNull();
    expect(document.querySelector('[data-slot="call-bar"]')).toBeNull();
  });

  /** Your call's room, at a phone and at wide: the bar must stay whenever the stage's controls are not on screen. */
  describe.each([
    ['phone', WIDTH.phone],
    ['wide', WIDTH.wide],
  ])('at %s, your call\'s room without its controls on screen keeps the call bar', (_name, width) => {
    beforeEach(() => mockViewport(width));

    it('a stage that mounts no controls', () => {
      renderWithProviders(wrap(frame({ ...stageScreen, Stage: () => <h1>Squad Up</h1> }, true)));
      expect(screen.getByRole('button', { name: 'Deafen' })).toBeInTheDocument();
    });

    it('the stage throws: the error in the centre, and the call bar', () => {
      const consoleError = vi.spyOn(console, 'error').mockImplementation(() => undefined);
      const Crashing = () => {
        throw new Error('stage crashed');
      };
      renderWithProviders(wrap(frame({ ...stageScreen, Stage: Crashing }, true)));
      expect(screen.getByRole('heading', { name: "Couldn't show this screen" })).toBeInTheDocument();
      expect(screen.getByRole('button', { name: 'Deafen' })).toBeInTheDocument();
      consoleError.mockRestore();
    });

    it('the stage suspends on entry: the skeleton, and the call bar', () => {
      const never = new Promise<never>(() => undefined);
      const Loading = () => {
        throw never;
      };
      renderWithProviders(wrap(frame({ ...stageScreen, Stage: Loading }, true)));
      expect(screen.queryByRole('button', { name: 'Leave' })).toBeNull();
      expect(screen.getByRole('button', { name: 'Deafen' })).toBeInTheDocument();
    });

    it('the stage suspends again after its controls showed: the call bar comes back, and goes once they show again', async () => {
      const gate = { promise: null as Promise<void> | null, release: () => undefined as void };
      function Suspending(): React.JSX.Element {
        if (gate.promise !== null) throw gate.promise;
        return <Room />;
      }
      const suspending: StageScreen = { ...stageScreen, Stage: Suspending };
      const { rerender } = renderWithProviders(wrap(frame(suspending, true)));
      expect(screen.getByRole('button', { name: 'Leave' })).toBeInTheDocument();
      expect(screen.queryByRole('button', { name: 'Deafen' })).toBeNull();

      gate.promise = new Promise<void>((resolve) => {
        gate.release = () => {
          gate.promise = null;
          resolve();
        };
      });
      rerender(wrap(frame(suspending, true, 'vc-1', 'Squad Up ')));
      expect(screen.getByRole('button', { name: 'Deafen' })).toBeInTheDocument();

      await act(async () => gate.release());
      expect(screen.getByRole('button', { name: 'Leave' })).toBeVisible();
      expect(screen.queryByRole('button', { name: 'Deafen' })).toBeNull();
    });
  });

  it('back from your room to a chat: the call bar again, and the controls are no longer counted', () => {
    mockViewport(WIDTH.wide);
    const { rerender } = renderWithProviders(wrap(frame(stageScreen, true)));
    expect(screen.queryByRole('button', { name: 'Deafen' })).toBeNull();
    rerender(wrap(frame(chatScreen, true, 'ch-1')));
    expect(screen.getByRole('button', { name: 'Deafen' })).toBeInTheDocument();
    // And into the room again: replaced again (the count went back to zero, not below).
    rerender(wrap(frame(stageScreen, true)));
    expect(screen.queryByRole('button', { name: 'Deafen' })).toBeNull();
  });

  it('a room names its main "Room" while its title loads', () => {
    mockViewport(WIDTH.wide);
    renderWithProviders(wrap(frame(stageScreen, false, 'vc-1', null)));
    expect(screen.getByRole('main', { name: 'Room' })).toBeInTheDocument();
  });

  it("Escape's mark-as-read gets no channel on a room, and the open channel on a chat", () => {
    mockViewport(WIDTH.wide);
    const { rerender } = renderWithProviders(wrap(frame(chatScreen, false, 'ch-1')));
    expect(shortcuts.props[shortcuts.props.length - 1]).toEqual({ communityId: 'c-1', channelId: 'ch-1' });
    rerender(wrap(frame(stageScreen, false)));
    expect(shortcuts.props[shortcuts.props.length - 1]).toEqual({ communityId: 'c-1', channelId: null });
  });

  it("the voice debug host follows the call: one on your call's stage, none in a room that is not your call", () => {
    mockViewport(WIDTH.wide);
    const { rerender } = renderWithProviders(wrap(frame(stageScreen, true)));
    expect(screen.getAllByTestId('voice-debug-host')).toHaveLength(1);
    rerender(wrap(frame(stageScreen, false)));
    expect(screen.queryByTestId('voice-debug-host')).toBeNull();
  });

  it("at wide, an inline call has one voice debug host, and it goes when the call does: none while the call is ending", () => {
    mockViewport(WIDTH.wide);
    const inline = { shown: true };
    const dmScreen: ThreeIslandsScreen = {
      ...chatScreen,
      right: null,
      Centre: () => (
        <>
          <h1>aiko</h1>
          {inline.shown && <RoomControls />}
        </>
      ),
      useTitle: () => 'aiko',
    };
    const { rerender } = renderWithProviders(wrap(frame(dmScreen, false, 'ch-1', 'aiko')));
    expect(screen.getAllByTestId('voice-debug-host')).toHaveLength(1);

    // The call is on its way out: its controls are still mounted, and the call slot is already gone.
    call.shown = false;
    rerender(wrap(frame({ ...dmScreen }, false, 'ch-1', 'aiko')));
    expect(screen.queryByTestId('voice-debug-host')).toBeNull();

    call.shown = true;
    rerender(wrap(frame({ ...dmScreen }, false, 'ch-1', 'aiko')));
    expect(screen.getAllByTestId('voice-debug-host')).toHaveLength(1);

    // Hidden: its controls go, and the host with them (the call bar is back).
    inline.shown = false;
    rerender(wrap(frame({ ...dmScreen }, false, 'ch-1', 'aiko')));
    expect(screen.queryByTestId('voice-debug-host')).toBeNull();
  });
});
