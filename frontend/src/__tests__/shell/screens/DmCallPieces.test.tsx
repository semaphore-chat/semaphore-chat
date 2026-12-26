/**
 * The DM call pieces (#848 C4, V3b): absent tiles (greyed, "Calling…" while ringing, "Not in the call" otherwise, no
 * menu, no Watch), the inline room (no h1, header actions, null community), and the DmCallPrompt in every mode.
 */
import { describe, expect, it, vi } from 'vitest';
import { fireEvent, screen } from '@testing-library/react';
import type { StageTile, VoiceStage } from '../../../data/voiceStage';
import type { VoiceRoomPeople, VoiceRoomPerson } from '../../../data/voiceRoom';

const menu = vi.hoisted(() => ({ communityIds: [] as (string | null)[] }));

vi.mock('../../../data/voiceUserMenu', () => ({
  useVoiceUserMenu: (_identity: string, communityId: string | null) => {
    menu.communityIds.push(communityId);
    return {
      isLocal: false,
      canServerMute: communityId !== null,
      serverMuted: false,
      muteFailed: false,
      toggleServerMute: vi.fn(async () => true),
      openProfile: vi.fn(),
    };
  },
}));
vi.mock('../../../data/participantVolume', () => ({
  useParticipantVolume: () => ({ percent: 100, muted: false, setPercent: vi.fn(), toggleMuted: vi.fn(), hasTrack: true }),
}));
vi.mock('../../../hooks/useAuthenticatedImage', () => ({
  useAuthenticatedImage: () => ({ blobUrl: null, loading: false, error: null }),
}));

import { RoomCall } from '../../../shell/lounge/screens/room/RoomCall';
import { RoomTile } from '../../../shell/lounge/screens/room/RoomTile';
import { Button } from '../../../kit';
import { DmCallPrompt } from '../../../shell/lounge/screens/room/DmCallPrompt';
import { renderWithKit } from '../../test-utils/renderWithKit';

const noop = () => undefined;
const person = (id: string, name: string): VoiceRoomPerson => ({ id, name, avatarFileId: null, deafened: false, serverMuted: false });

const tile = (overrides: Partial<StageTile> = {}): StageTile => ({
  id: 'u-pri:absent',
  kind: 'absent',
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

const stageApi = { watch: vi.fn(), stopWatchingTile: vi.fn() };

describe('RoomTile: absent', () => {
  it('"Not in the call" when the call is not ringing them', () => {
    renderWithKit(<RoomTile tile={tile()} stage={stageApi} />);
    expect(screen.getByRole('group', { name: 'pri, not in the call' })).toBeInTheDocument();
    expect(screen.getByText('Not in the call')).toBeInTheDocument();
    expect(screen.queryByText('Calling…')).toBeNull();
  });

  it('"Calling…" while the call rings them', () => {
    renderWithKit(<RoomTile tile={tile({ ringing: true })} stage={stageApi} />);
    expect(screen.getByRole('group', { name: 'pri, calling' })).toBeInTheDocument();
    expect(screen.getByText('Calling…')).toBeInTheDocument();
    expect(screen.queryByText('Not in the call')).toBeNull();
  });

  it('has no Watch, no buttons and no menu, even when flagged offered', () => {
    const onOpenActions = vi.fn();
    renderWithKit(<RoomTile tile={tile({ offered: true })} stage={stageApi} onOpenActions={onOpenActions} />);
    expect(screen.queryByRole('button')).toBeNull();
    fireEvent.contextMenu(screen.getByRole('group'));
    expect(onOpenActions).not.toHaveBeenCalled();
  });
});

const PEOPLE: VoiceRoomPeople = {
  people: [person('me', 'you'), person('u-aiko', 'aiko')],
  users: [],
  count: 2,
  speaking: new Set(),
  youAreHere: true,
  localIdentity: 'me',
  status: 'success',
  isLoading: false,
  error: null,
};

const avatar = (id: string, name: string): StageTile => tile({ id: `${id}:avatar`, kind: 'avatar', identity: id, name });

function stageOf(): VoiceStage {
  const grid = [avatar('me', 'you'), avatar('u-aiko', 'aiko'), tile()];
  return {
    tiles: grid,
    focus: null,
    strip: [],
    grid,
    people: PEOPLE,
    watch: noop,
    stopWatchingTile: noop,
    focusId: null,
    setFocus: noop,
  };
}

describe('RoomCall: inline', () => {
  it('stage (default) names the room in an h1; inline does not, and says who is here', () => {
    const { unmount } = renderWithKit(<RoomCall layout="grid" onLayoutChange={() => {}} name="Squad" stage={stageOf()} controls={<div />} communityId="c-1" />);
    expect(screen.getByRole('heading', { level: 1, name: 'Squad' })).toBeInTheDocument();
    unmount();
    renderWithKit(<RoomCall layout="grid" onLayoutChange={() => {}} variant="inline" name="Squad" stage={stageOf()} controls={<div />} communityId={null} />);
    expect(screen.queryByRole('heading')).toBeNull();
    expect(screen.getByText('2 here')).toBeInTheDocument();
  });

  it('shows the header actions (inline only), before People', () => {
    renderWithKit(
      <RoomCall layout="grid" onLayoutChange={() => {}}
        variant="inline"
        name="Squad"
        stage={stageOf()}
        controls={<div />}
        communityId={null}
        headerActions={<button type="button">Make the call full size</button>}
      />,
    );
    const buttons = screen.getAllByRole('button').map((button) => button.getAttribute('aria-label') ?? button.textContent);
    expect(buttons.indexOf('Make the call full size')).toBeLessThan(buttons.indexOf('Show people, 2'));
  });

  it('draws the absent tile in the grid, and a right-click on it opens no menu', () => {
    renderWithKit(<RoomCall layout="grid" onLayoutChange={() => {}} variant="inline" name="Squad" stage={stageOf()} controls={<div />} communityId={null} />);
    const absent = screen.getByRole('group', { name: 'pri, not in the call' });
    fireEvent.contextMenu(absent, { clientX: 5, clientY: 5 });
    expect(screen.queryByRole('dialog')).toBeNull();
  });

  it('a person in the call opens a menu with no server mute when the community is null', async () => {
    menu.communityIds.length = 0;
    renderWithKit(<RoomCall layout="grid" onLayoutChange={() => {}} variant="inline" name="Squad" stage={stageOf()} controls={<div />} communityId={null} />);
    fireEvent.contextMenu(screen.getByRole('group', { name: 'aiko' }), { clientX: 5, clientY: 5 });
    expect(await screen.findByRole('dialog', { name: 'Options for aiko' })).toBeInTheDocument();
    expect(menu.communityIds.every((id) => id === null)).toBe(true);
    expect(screen.queryByRole('button', { name: /server mute/i })).toBeNull();
  });
});

const FACES = ['aiko', 'pri', 'dropbear', 'mo', 'lune'].map((name) => ({ name }));

describe('DmCallPrompt', () => {
  it('available: who is in the call, how many, and Join call', async () => {
    const onJoin = vi.fn();
    const { user } = renderWithKit(<DmCallPrompt mode="available" people={FACES.slice(0, 2)} onJoin={onJoin} />);
    expect(screen.getByText('2 in the call')).toBeInTheDocument();
    expect(screen.getByText('aiko, pri')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Decline' })).toBeNull();
    await user.click(screen.getByRole('button', { name: 'Join call' }));
    expect(onJoin).toHaveBeenCalledTimes(1);
  });

  it('one person says "1 in the call"; more than four faces end in "+N"', () => {
    const { unmount } = renderWithKit(<DmCallPrompt mode="available" people={FACES.slice(0, 1)} />);
    expect(screen.getByText('1 in the call')).toBeInTheDocument();
    unmount();
    renderWithKit(<DmCallPrompt mode="available" people={FACES} />);
    expect(screen.getByText('5 in the call')).toBeInTheDocument();
    expect(screen.getByRole('img', { name: 'aiko, pri, dropbear, mo and 1 more' })).toBeInTheDocument();
    expect(screen.getByText('+1')).toBeInTheDocument();
  });

  it('a count beyond the listed people wins', () => {
    renderWithKit(<DmCallPrompt mode="available" people={FACES.slice(0, 2)} count={9} />);
    expect(screen.getByText('9 in the call')).toBeInTheDocument();
    // The "+N" counts the people not listed too: 2 faces of 9.
    expect(screen.getByText('+7')).toBeInTheDocument();
  });

  it('ringing: "{caller} is calling…" with Join and Decline', async () => {
    const onJoin = vi.fn();
    const onDecline = vi.fn();
    const { user } = renderWithKit(
      <DmCallPrompt mode="ringing" caller="aiko" people={FACES.slice(0, 1)} onJoin={onJoin} onDecline={onDecline} />,
    );
    expect(screen.getByText('aiko is calling…')).toBeInTheDocument();
    // Answering is the positive variant: the same fill as a reference button, whatever the accent.
    renderWithKit(<Button variant="positive">Reference</Button>);
    const fill = (name: string) => getComputedStyle(screen.getByRole('button', { name })).backgroundColor;
    expect(fill('Join call')).toBe(fill('Reference'));
    expect(fill('Decline')).not.toBe(fill('Reference'));
    await user.click(screen.getByRole('button', { name: 'Decline' }));
    await user.click(screen.getByRole('button', { name: 'Join call' }));
    expect(onDecline).toHaveBeenCalledTimes(1);
    expect(onJoin).toHaveBeenCalledTimes(1);
  });

  it('rejoining: "Rejoining…" and nothing to press', () => {
    renderWithKit(<DmCallPrompt mode="rejoining" />);
    expect(screen.getByRole('status')).toHaveTextContent('Rejoining…');
    expect(screen.queryByRole('button')).toBeNull();
  });

  it('elsewhere: says that joining moves you, and Join is still there', () => {
    renderWithKit(<DmCallPrompt mode="available" people={FACES.slice(0, 2)} elsewhere="Movie Night" />);
    expect(screen.getByText('Joining moves you from Movie Night')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Join call' })).toBeEnabled();
    expect(screen.getByRole('button', { name: 'Join call' })).toHaveAccessibleDescription('Joining moves you from Movie Night');
  });

  it('says nothing about moving when you are in no other call', () => {
    renderWithKit(<DmCallPrompt mode="available" people={FACES.slice(0, 2)} />);
    expect(screen.queryByText(/moves you/)).toBeNull();
    expect(screen.getByRole('button', { name: 'Join call' })).toHaveAccessibleDescription('');
  });
});
