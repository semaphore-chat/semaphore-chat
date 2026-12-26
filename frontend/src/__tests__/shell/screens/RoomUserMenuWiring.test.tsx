/**
 * The stage's menu wiring: a People row's "More options" button opens the menu anchored there, a right-click (or
 * the menu key) on a tile opens it at that tile, and a focused remote share with audio gets a Volume button whose
 * popover holds the stream slider. A share without audio has no such button.
 */
import type { JSX } from 'react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { MemoryRouter, useNavigate } from 'react-router-dom';
import type { StageTile, VoiceStage } from '../../../data/voiceStage';
import type { VoiceRoomPeople, VoiceRoomPerson } from '../../../data/voiceRoom';

const m = vi.hoisted(() => ({
  shareHasTrack: false,
  userMenu: {
    isLocal: false,
    canServerMute: false,
    serverMuted: false,
    muteFailed: false,
    toggleServerMute: vi.fn(async () => true),
    removeFromCall: vi.fn(async () => undefined),
    openProfile: vi.fn(),
  },
  volume: { percent: 100, muted: false, setPercent: vi.fn(), toggleMuted: vi.fn(), hasTrack: true },
}));

vi.mock('../../../data/participantVolume', () => ({
  useParticipantVolume: (_identity: string, source: 'voice' | 'share') => ({
    ...m.volume,
    hasTrack: source === 'share' ? m.shareHasTrack : true,
  }),
}));

vi.mock('../../../data/voiceUserMenu', () => ({
  useVoiceUserMenu: () => m.userMenu,
}));

vi.mock('../../../hooks/useAuthenticatedImage', () => ({
  useAuthenticatedImage: () => ({ blobUrl: null, loading: false, error: null }),
}));

import { RoomCall } from '../../../shell/lounge/screens/room/RoomCall';
import { renderWithKit } from '../../test-utils/renderWithKit';

const noop = () => undefined;

const person = (id: string, name: string): VoiceRoomPerson => ({ id, name, avatarFileId: null, deafened: false, serverMuted: false });

const PEOPLE: VoiceRoomPeople = {
  people: [person('me', 'you'), person('u-pri', 'pri'), person('u-drop', 'dropbear')],
  users: [],
  count: 3,
  speaking: new Set(),
  youAreHere: true,
  localIdentity: 'me',
  status: 'success',
  isLoading: false,
  error: null,
};

const tile = (overrides: Partial<StageTile> = {}): StageTile => ({
  id: 'u-pri:avatar',
  kind: 'avatar',
  identity: 'u-pri',
  name: 'pri',
  avatarFileId: null,
  isLocal: false,
  watched: false,
  offered: false,
  track: null,
  speaking: false,
  deafened: false,
  serverMuted: false,
  ...overrides,
});

function stageOf(overrides: Partial<VoiceStage> = {}): VoiceStage {
  const stage = {
    focus: null,
    strip: [],
    grid: [tile()],
    people: PEOPLE,
    watch: noop,
    stopWatchingTile: noop,
    focusId: null,
    setFocus: noop,
    ...overrides,
  };
  return { ...stage, tiles: [...(stage.focus ? [stage.focus] : []), ...stage.strip, ...stage.grid] };
}

function renderRoom(stage: VoiceStage): JSX.Element {
  return <RoomCall layout={stage.focus ? 'sidebar' : 'grid'} onLayoutChange={() => {}} name="Squad Up" stage={stage} controls={<div />} communityId="c-1" />;
}

beforeEach(() => {
  vi.clearAllMocks();
  m.shareHasTrack = false;
  m.userMenu.canServerMute = false;
  m.userMenu.muteFailed = false;
});

describe('the voice stage menu wiring', () => {
  it("a People row's More options button opens the menu anchored to it", async () => {
    const { user } = renderWithKit(renderRoom(stageOf()));
    await user.click(screen.getByRole('button', { name: 'Show people, 3' }));
    const sheet = await screen.findByRole('dialog', { name: 'People' });
    const more = within(sheet).getByRole('button', { name: 'More options for pri' });
    await user.click(more);
    const menu = await screen.findByRole('dialog', { name: 'Options for pri' });
    expect(within(menu).getByRole('slider', { name: 'User volume' })).toBeInTheDocument();
    expect(within(menu).getByRole('button', { name: 'View profile' })).toBeInTheDocument();
  });

  it("a tile's context menu opens the person's menu", async () => {
    renderWithKit(renderRoom(stageOf()));
    const pri = screen.getByRole('group', { name: 'pri' });
    fireEvent.contextMenu(pri, { clientX: 30, clientY: 40 });
    expect(await screen.findByRole('dialog', { name: 'Options for pri' })).toBeInTheDocument();
  });

  it('closes the menu when its person leaves the room', async () => {
    const { user, rerender } = renderWithKit(renderRoom(stageOf()));
    await user.click(screen.getByRole('button', { name: 'Show people, 3' }));
    const sheet = await screen.findByRole('dialog', { name: 'People' });
    await user.click(within(sheet).getByRole('button', { name: 'More options for pri' }));
    expect(await screen.findByRole('dialog', { name: 'Options for pri' })).toBeInTheDocument();

    rerender(
      renderRoom(
        stageOf({
          people: { ...PEOPLE, people: PEOPLE.people.filter((p) => p.id !== 'u-pri'), count: 2 },
        }),
      ),
    );
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Options for pri' })).toBeNull());
  });

  it("passes the person's deafened state into their menu", async () => {
    const deaf = { ...person('u-pri', 'pri'), deafened: true };
    const { user } = renderWithKit(
      renderRoom(stageOf({ people: { ...PEOPLE, people: [PEOPLE.people[0], deaf, PEOPLE.people[2]] } })),
    );
    await user.click(screen.getByRole('button', { name: 'Show people, 3' }));
    const sheet = await screen.findByRole('dialog', { name: 'People' });
    await user.click(within(sheet).getByRole('button', { name: 'More options for pri' }));
    const menu = await screen.findByRole('dialog', { name: 'Options for pri' });
    expect(within(menu).getByLabelText('Deafened')).toBeInTheDocument();
  });

  it('shows a failed server mute in the menu', async () => {
    m.userMenu.canServerMute = true;
    m.userMenu.muteFailed = true;
    renderWithKit(renderRoom(stageOf()));
    fireEvent.contextMenu(screen.getByRole('group', { name: 'pri' }), { clientX: 30, clientY: 40 });
    const menu = await screen.findByRole('dialog', { name: 'Options for pri' });
    expect(within(menu).getByRole('alert')).toHaveTextContent("Couldn't mute pri");
  });

  it('returns focus to the tile after a keyboard-opened menu closes', async () => {
    const { user } = renderWithKit(
      renderRoom(
        stageOf({
          grid: [tile()],
          strip: [tile({ id: 'u-drop:camera', kind: 'camera', identity: 'u-drop', name: 'dropbear' })],
        }),
      ),
    );
    const tileButton = screen.getByRole('button', { name: 'Show dropbear on stage' });
    fireEvent.contextMenu(tileButton, { button: -1 });
    expect(await screen.findByRole('dialog', { name: 'Options for dropbear' })).toBeInTheDocument();
    await user.keyboard('{Escape}');
    await waitFor(() => expect(tileButton).toHaveFocus());
  });

  it('a focused remote share with audio has a Volume button and its stream popover', async () => {
    m.shareHasTrack = true;
    const { user } = renderWithKit(
      renderRoom(
        stageOf({
          focus: tile({ id: 'u-drop:screen', kind: 'screen', identity: 'u-drop', name: 'dropbear', watched: true, offered: false }),
        }),
      ),
    );
    const volume = screen.getByRole('button', { name: 'Stream volume for dropbear' });
    await user.click(volume);
    const panel = await screen.findByRole('dialog', { name: 'Stream volume for dropbear' });
    expect(within(panel).getByRole('slider', { name: 'Stream volume' })).toBeInTheDocument();
    expect(within(panel).getByRole('checkbox', { name: 'Mute for me' })).toBeInTheDocument();
  });

  it('a share without audio has no Volume button', () => {
    m.shareHasTrack = false;
    renderWithKit(
      renderRoom(
        stageOf({
          focus: tile({ id: 'u-drop:screen', kind: 'screen', identity: 'u-drop', name: 'dropbear', watched: true, offered: false }),
        }),
      ),
    );
    expect(screen.getByRole('button', { name: 'Stop watching' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Stream volume for dropbear' })).toBeNull();
  });
});

describe('"Mute soundboard" on the stage menu (#1309)', () => {
  const open = async (dm = false) => {
    const stage = stageOf();
    const view = renderWithKit(<RoomCall layout="grid" onLayoutChange={() => {}} name="Squad Up" stage={stage} controls={<div />} communityId={dm ? null : 'c-1'} />);
    fireEvent.contextMenu(screen.getByRole('group', { name: 'pri' }), { clientX: 30, clientY: 40 });
    await screen.findByRole('dialog', { name: 'Options for pri' });
    return view;
  };

  it('mutes that person on this device', async () => {
    const { user } = await open();
    await user.click(screen.getByRole('checkbox', { name: 'Mute soundboard' }));
    expect(localStorage.getItem('soundboard-muted:u-pri')).toBe('1');
    expect(screen.getByRole('checkbox', { name: 'Mute soundboard' })).toBeChecked();
    localStorage.clear();
  });

  it('is not offered in a DM', async () => {
    await open(true);
    expect(screen.queryByRole('checkbox', { name: 'Mute soundboard' })).toBeNull();
  });
});

describe('the in-call menu and the route', () => {
  it('closes when the route changes under it', async () => {
    let navigateTo: (path: string) => void = () => undefined;
    function Nav() {
      const navigate = useNavigate();
      navigateTo = (path) => void navigate(path);
      return null;
    }
    renderWithKit(
      <MemoryRouter>
        <Nav />
        {renderRoom(stageOf())}
      </MemoryRouter>,
    );
    fireEvent.contextMenu(screen.getByRole('group', { name: 'pri' }), { clientX: 30, clientY: 40 });
    expect(await screen.findByRole('dialog', { name: 'Options for pri' })).toBeInTheDocument();
    act(() => navigateTo('/community/c-2/channel/x'));
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Options for pri' })).toBeNull());
  });
});

describe('"Remove from call" on the stage menu (#1270)', () => {
  const openMenu = async (communityId: string | null = 'c-1') => {
    const view = renderWithKit(<RoomCall layout="grid" onLayoutChange={() => {}} name="Squad Up" stage={stageOf()} controls={<div />} communityId={communityId} />);
    fireEvent.contextMenu(screen.getByRole('group', { name: 'pri' }), { clientX: 30, clientY: 40 });
    await screen.findByRole('dialog', { name: 'Options for pri' });
    return view;
  };
  const ask = async (user: ReturnType<typeof renderWithKit>['user']) => {
    await user.click(screen.getByRole('button', { name: 'Remove from call' }));
    return screen.findByRole('dialog', { name: 'Remove pri from the call?' });
  };

  beforeEach(() => {
    m.userMenu.canServerMute = true;
    m.userMenu.removeFromCall.mockImplementation(async () => undefined);
  });

  it('asks first, removes, and closes the menu', async () => {
    const { user } = await openMenu();
    const dialog = await ask(user);
    expect(dialog).toHaveTextContent('They can join again.');
    expect(m.userMenu.removeFromCall).not.toHaveBeenCalled();
    await user.click(within(dialog).getByRole('button', { name: 'Remove' }));
    expect(m.userMenu.removeFromCall).toHaveBeenCalledTimes(1);
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Options for pri' })).toBeNull());
  });

  it('does nothing on Cancel', async () => {
    const { user } = await openMenu();
    const dialog = await ask(user);
    await user.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Remove pri from the call?' })).toBeNull());
    expect(m.userMenu.removeFromCall).not.toHaveBeenCalled();
    expect(screen.getByRole('dialog', { name: 'Options for pri' })).toBeInTheDocument();
  });

  it("stays open with the server's refusal", async () => {
    m.userMenu.removeFromCall.mockImplementation(async () => {
      throw { statusCode: 403, message: 'You can only remove someone you outrank' };
    });
    const { user } = await openMenu();
    const dialog = await ask(user);
    await user.click(within(dialog).getByRole('button', { name: 'Remove' }));
    expect(await within(dialog).findByRole('alert')).toHaveTextContent('You can only remove someone you outrank');
  });

  it('closes the confirm when they leave before it is answered', async () => {
    const { user, rerender } = await openMenu();
    await ask(user);
    rerender(
      renderRoom(stageOf({ people: { ...PEOPLE, people: PEOPLE.people.filter((p) => p.id !== 'u-pri'), count: 2 } })),
    );
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Remove pri from the call?' })).toBeNull());
    expect(m.userMenu.removeFromCall).not.toHaveBeenCalled();
  });

  it('closes the confirm when you may no longer moderate them', async () => {
    const { user, rerender } = await openMenu();
    await ask(user);
    m.userMenu.canServerMute = false;
    rerender(renderRoom(stageOf()));
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Remove pri from the call?' })).toBeNull());
    expect(screen.queryByRole('button', { name: 'Remove from call' })).toBeNull();
  });

  it('is not offered without the right', async () => {
    m.userMenu.canServerMute = false;
    await openMenu();
    expect(screen.queryByRole('button', { name: 'Remove from call' })).toBeNull();
  });
});
