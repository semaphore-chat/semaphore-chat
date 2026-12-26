/**
 * The Lounge voice room (shell/lounge/screens/room): what each mode shows, that nothing joins by itself, the
 * join controls by permission, the tiles' media lifetime, the controls (and when they register with the frame),
 * and the People Sheet.
 *
 * Real: the kit, `roomMode`, `stageTiles`, `useJoinVoiceRoom`, the room's components. Fake: the voice connection
 * (state and actions), the people, the call bar model, permissions and the media (tracks are spies).
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { VoiceSessionType, type VoiceState } from '../../../contexts/VoiceContext';
import type { VoiceRoomPeople, VoiceRoomPerson } from '../../../data/voiceRoom';
import type { CallVideo, CallVideoTrack } from '../../../data/callVideo';
import { MemoryRouter } from 'react-router-dom';
import { mockViewport, WIDTH } from '../../kit/layout/matchMedia';

const m = vi.hoisted(() => ({
  state: {} as Record<string, unknown>,
  joinVoiceChannel: vi.fn(),
  leaveVoiceChannel: vi.fn(),
  toggleVideo: vi.fn(),
  toggleScreenShare: vi.fn(),
  people: {} as unknown,
  remote: null as unknown,
  localCamera: null as unknown,
  localScreen: null as unknown,
  model: null as unknown,
  absent: [] as unknown[],
  can: { connect: true, speak: true } as Record<string, boolean>,
  publish: { canVideo: true, canShare: true },
  replay: [] as { id: string; name: string }[],
  watch: vi.fn(),
  stopWatching: vi.fn(),
  stopWatchingTile: vi.fn(),
}));

vi.mock('../../../hooks/useVoiceConnection', () => ({
  useVoiceConnection: () => ({
    state: m.state,
    actions: {
      joinVoiceChannel: m.joinVoiceChannel,
      leaveVoiceChannel: m.leaveVoiceChannel,
      toggleVideo: m.toggleVideo,
      toggleScreenShare: m.toggleScreenShare,
    },
  }),
}));
vi.mock('../../../data/voiceRoom', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../../../data/voiceRoom')>()),
  useVoiceRoomPeople: () => m.people,
}));
vi.mock('../../../data/voiceStage', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../../../data/voiceStage')>();
  const { useState: useS } = await import('react');
  return {
    ...actual,
    useVoiceStage: () => {
      const [focusId, setFocus] = useS<string | null>(null);
      return {
        ...actual.stageTiles({
          people: m.people as VoiceRoomPeople,
          remote: m.remote as Pick<CallVideo, 'tiles'> | null,
          local: { camera: m.localCamera as CallVideoTrack | null, screen: m.localScreen as CallVideoTrack | null },
          youId: 'me',
          focusId,
          absent: m.absent as never,
        }),
        people: m.people,
        watch: m.watch,
        stopWatchingTile: m.stopWatchingTile,
        focusId,
        setFocus,
      };
    },
  };
});
vi.mock('../../../data/replayNotice', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../../../data/replayNotice')>()),
  useReplayNotice: () => ({ people: m.replay, dismiss: () => undefined }),
}));
vi.mock('../../../data/callBar', () => ({ useCallBarModel: () => m.model }));
vi.mock('../../../data/touchFirst', () => ({ useTouchFirst: () => false }));
vi.mock('../../../hooks/useLocalMediaState', () => ({
  useLocalMediaState: () => ({ isCameraEnabled: false, isScreenShareEnabled: false, isMicrophoneEnabled: true }),
}));
vi.mock('../../../hooks/useVoicePublishPermissions', () => ({ useVoicePublishPermissions: () => m.publish }));
vi.mock('../../../hooks/useChannelPermissions', () => ({
  useChannelPermissions: () => ({ can: (capability: string) => m.can[capability] ?? true }),
}));
vi.mock('../../../hooks/useCurrentUser', () => ({ useCurrentUser: () => ({ user: { id: 'me' } }) }));
vi.mock('../../../hooks/useAuthenticatedImage', () => ({ useAuthenticatedImage: () => ({ blobUrl: null }) }));
vi.mock('../../../hooks/useSound', () => ({ playSound: vi.fn(), Sounds: { error: 'error' } }));
vi.mock('../../../utils/logger', () => ({
  logger: { dev: vi.fn(), info: vi.fn(), warn: vi.fn(), error: vi.fn(), debug: vi.fn() },
}));
const channel = vi.hoisted(() => ({
  value: {
    id: 'vc-1',
    name: 'Squad Up',
    communityId: 'c-1',
    type: 'VOICE',
    isPrivate: false,
    createdAt: '2026-01-01T00:00:00.000Z',
  } as unknown,
}));
vi.mock('../../../shell/lounge/screens/chat/channelTitle', () => ({
  useRouteChannel: () => ({ channel: channel.value, loaded: true, status: 'success', error: null, refetch: () => {} }),
}));

import { AppFrame } from '../../../kit';
import { keepCallViewFor } from '../../../data/callViewStore';
import { absentTiles } from '../../../data/voiceStage';
import { VOICE_SETTINGS_STORAGE_KEY } from '../../../features/voice/soundboardVolume';
import { setRecoveryPending } from '../../../data/voiceRecovery';
import { setPendingVoiceJoin } from '../../../data/voiceJoin';
import { NO_STAGE_CHROME, StageChromeContext } from '../../../shell/lounge/screen';
import VoiceRoom from '../../../shell/lounge/screens/room/VoiceRoom';
import { fakeCallBarModel, fakeTile } from '../../../stories/fixtures/callBarFixtures';
import { renderWithKit } from '../../test-utils/renderWithKit';

const PARAMS = { communityId: 'c-1', channelId: 'vc-1' };

const person = (id: string, name: string, extra: Partial<VoiceRoomPerson> = {}): VoiceRoomPerson => ({
  id,
  name,
  avatarFileId: null,
  deafened: false,
  serverMuted: false,
  ...extra,
});

function peopleOf(list: VoiceRoomPerson[], extra: Partial<VoiceRoomPeople> = {}): VoiceRoomPeople {
  return {
    people: list,
    users: [],
    count: list.length,
    speaking: new Set(),
    youAreHere: false,
    localIdentity: 'me',
    status: 'success',
    isLoading: false,
    error: null,
    ...extra,
  };
}

function voiceState(extra: Partial<VoiceState>): Record<string, unknown> {
  return {
    isConnected: false,
    isConnecting: false,
    contextType: VoiceSessionType.Channel,
    currentChannelId: null,
    connectingChannelId: null,
    currentDmGroupId: null,
    channelName: null,
    dmGroupName: null,
    reconnect: null,
    room: null,
    ...extra,
  };
}

const IN_ROOM = { isConnected: true, currentChannelId: 'vc-1', channelName: 'Squad Up' } as const;

function track(): CallVideoTrack & { attach: ReturnType<typeof vi.fn>; detach: ReturnType<typeof vi.fn>; stop: ReturnType<typeof vi.fn> } {
  return {
    attach: vi.fn((element: HTMLMediaElement) => element),
    detach: vi.fn((element: HTMLMediaElement) => element),
    stop: vi.fn(),
  };
}

function roomTree(chrome: { registerCallControls: () => () => void } = NO_STAGE_CHROME) {
  return (
    <MemoryRouter>
      <StageChromeContext value={chrome}>
        <AppFrame>
          <VoiceRoom params={PARAMS} />
        </AppFrame>
      </StageChromeContext>
    </MemoryRouter>
  );
}

function renderRoom(chrome: { registerCallControls: () => () => void } = NO_STAGE_CHROME): ReturnType<typeof renderWithKit> {
  return renderWithKit(roomTree(chrome));
}

function setDisplayMedia(on: boolean) {
  Object.defineProperty(navigator, 'mediaDevices', {
    configurable: true,
    value: on ? { getDisplayMedia: vi.fn() } : {},
  });
}

beforeEach(() => {
  m.replay = [];
});

beforeEach(() => {
  localStorage.clear();
  vi.clearAllMocks();
  keepCallViewFor(null);
  m.absent = [];
  m.state = voiceState({});
  m.people = peopleOf([person('u-1', 'dropbear'), person('u-2', 'pri')]);
  m.remote = null;
  m.localCamera = null;
  m.localScreen = null;
  m.model = fakeCallBarModel();
  m.can = { connect: true, speak: true };
  m.publish = { canVideo: true, canShare: true };
  m.joinVoiceChannel.mockResolvedValue(undefined);
  m.toggleVideo.mockResolvedValue(undefined);
  m.toggleScreenShare.mockResolvedValue(undefined);
  setDisplayMedia(true);
  setRecoveryPending(null);
});
afterEach(() => {
  act(() => setRecoveryPending(null));
  act(() => setPendingVoiceJoin(null));
});

describe('arriving on the room you are in', () => {
  it.each([
    ['connected', { ...IN_ROOM }],
    ['connecting', { isConnecting: true, currentChannelId: 'vc-1', connectingChannelId: 'vc-1', channelName: 'Squad Up' }],
    ['reconnecting', { ...IN_ROOM, reconnect: { attempt: 2, maxAttempts: 5, nextRetryAt: 0 } }],
  ])('shows the call and calls joinVoiceChannel zero times (%s)', async (_name, state) => {
    m.state = voiceState(state as Partial<VoiceState>);
    if (_name === 'reconnecting') m.model = fakeCallBarModel({ phase: 'reconnecting', reconnectAttempt: 2 });
    if (_name === 'connecting') m.model = fakeCallBarModel({ phase: 'connecting' });
    m.people = peopleOf([person('me', 'you'), person('u-1', 'dropbear')], { youAreHere: _name !== 'connecting' });
    renderRoom();
    expect(await screen.findByTestId('lounge-room-stage')).toBeInTheDocument();
    expect(screen.queryByTestId('lounge-room-prejoin')).toBeNull();
    expect(screen.queryByRole('button', { name: 'Join room' })).toBeNull();
    expect(m.joinVoiceChannel).not.toHaveBeenCalled();
  });

  it('connected here while the pending join is still set (presence pending) shows the call controls, not "Joining…"', async () => {
    m.state = voiceState({ ...IN_ROOM });
    m.people = peopleOf([person('me', 'you'), person('u-1', 'dropbear')], { youAreHere: true });
    act(() => setPendingVoiceJoin('vc-1'));
    renderRoom();
    expect(await screen.findByTestId('lounge-room-stage')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Leave call' })).toBeInTheDocument();
    expect(screen.queryByText('Joining…')).toBeNull();
  });
});

describe('before joining', () => {
  it('names the room, who is here, and shows their avatars', () => {
    renderRoom();
    expect(screen.getByRole('heading', { name: 'Squad Up' })).toBeInTheDocument();
    expect(screen.getByText('2 here')).toBeInTheDocument();
    const stage = screen.getByTestId('lounge-room-prejoin');
    expect(within(stage).getByRole('group', { name: 'dropbear' })).toBeInTheDocument();
    expect(within(stage).getByRole('group', { name: 'pri' })).toBeInTheDocument();
  });

  it("says nobody is here when it is empty", () => {
    m.people = peopleOf([]);
    renderRoom();
    expect(screen.getByText("Nobody's here yet")).toBeInTheDocument();
  });

  it('Join joins once; a double click joins once', async () => {
    let finish: () => void = () => {};
    m.joinVoiceChannel.mockReturnValue(new Promise<void>((resolve) => (finish = resolve)));
    renderRoom();
    const join = screen.getByRole('button', { name: 'Join room' });
    fireEvent.click(join);
    // The press makes the room joining at once: the Join button is gone, so a second press can only be the
    // shared join's 'busy'.
    fireEvent.click(join);
    expect(m.joinVoiceChannel).toHaveBeenCalledTimes(1);
    expect(m.joinVoiceChannel).toHaveBeenCalledWith('vc-1', 'Squad Up', 'c-1', false, '2026-01-01T00:00:00.000Z', undefined);
    await act(async () => finish());
  });

  it('a join for this room that is still running is joining: no Join on the stage, and it says "Joining…"', async () => {
    let finish: () => void = () => {};
    m.joinVoiceChannel.mockReturnValue(new Promise<void>((resolve) => (finish = resolve)));
    renderRoom();
    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: 'Join room' }));
    });
    expect(screen.queryByRole('button', { name: 'Join room' })).toBeNull();
    expect(screen.queryByRole('button', { name: 'Join muted' })).toBeNull();
    expect(screen.queryByRole('button', { name: 'Listen in' })).toBeNull();
    expect(screen.getByText('Joining…')).toBeInTheDocument();
    await act(async () => finish());
  });

  it('Join muted joins with startMuted', async () => {
    renderRoom();
    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: 'Join muted' }));
    });
    expect(m.joinVoiceChannel).toHaveBeenCalledWith('vc-1', 'Squad Up', 'c-1', false, expect.any(String), { startMuted: true });
  });

  it('says whose replay includes voices over the controls, and Dismiss hands the focus to the first one', async () => {
    m.replay = [{ id: 'u-2', name: 'pri' }];
    m.state = voiceState({ ...IN_ROOM });
    m.people = peopleOf([person('me', 'you'), person('u-2', 'pri')], { youAreHere: true });
    const view = renderRoom();
    expect(await screen.findByTestId('lounge-replay-notice')).toHaveTextContent("pri's replay includes voices");
    await view.user.click(screen.getByRole('button', { name: 'Dismiss' }));
    expect(screen.getByRole('button', { name: 'Mute' })).toHaveFocus();
  });

  it('moves focus to the mic when the join lands and the call view replaces the pre-join', async () => {
    const view = renderRoom();
    await view.user.click(screen.getByRole('button', { name: 'Join room' }));
    // The mocked connection tells the room nothing on its own: the provider's re-render is this rerender.
    m.state = voiceState({ ...IN_ROOM });
    m.people = peopleOf([person('me', 'you'), person('u-2', 'pri')], { youAreHere: true });
    view.rerender(roomTree());
    const mic = await screen.findByRole('button', { name: 'Mute' });
    await waitFor(() => expect(mic).toHaveFocus());
  });

  it('a join for another room locks this pre-join: nothing here can start a second one', () => {
    act(() => setPendingVoiceJoin('vc-other'));
    renderRoom();
    expect(screen.getByRole('button', { name: 'Join room' })).toBeDisabled();
    expect(screen.getByRole('button', { name: 'Join muted' })).toBeDisabled();
  });

  it('rejoining after a reload disables Join', () => {
    setRecoveryPending('vc-1');
    renderRoom();
    expect(screen.getByRole('button', { name: 'Join room' })).toBeDisabled();
    expect(screen.getByRole('button', { name: 'Join muted' })).toBeDisabled();
    expect(screen.getByText('Reconnecting…')).toBeInTheDocument();
    expect(screen.queryByTestId('lounge-room-stage')).toBeNull();
  });

  it('says where Join moves you from when your call is elsewhere', () => {
    m.state = voiceState({ isConnected: true, currentChannelId: 'vc-9', channelName: 'Movie Night' });
    renderRoom();
    expect(screen.getByText('Joining moves you from Movie Night')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Join room' })).toBeEnabled();
    expect(screen.queryByTestId('lounge-room-stage')).toBeNull();
  });

  describe('permissions', () => {
    it('full: Join room and Join muted', () => {
      renderRoom();
      expect(screen.getByRole('button', { name: 'Join room' })).toBeInTheDocument();
      expect(screen.getByRole('button', { name: 'Join muted' })).toBeInTheDocument();
      expect(screen.queryByRole('button', { name: 'Listen in' })).toBeNull();
    });

    it('listen-only: Listen in, which joins muted', async () => {
      m.can = { connect: true, speak: false };
      renderRoom();
      expect(screen.queryByRole('button', { name: 'Join room' })).toBeNull();
      expect(screen.queryByRole('button', { name: 'Join muted' })).toBeNull();
      await act(async () => {
        fireEvent.click(screen.getByRole('button', { name: 'Listen in' }));
      });
      expect(m.joinVoiceChannel).toHaveBeenCalledWith('vc-1', 'Squad Up', 'c-1', false, expect.any(String), { startMuted: true });
    });

    it('none: the reason and no button', () => {
      m.can = { connect: false, speak: false };
      renderRoom();
      expect(screen.getByText("You can't join this room")).toBeInTheDocument();
      expect(within(screen.getByTestId('lounge-room-prejoin').closest('main, div') as HTMLElement).queryByRole('button', { name: /Join|Listen/ })).toBeNull();
      expect(screen.queryByRole('button', { name: /Join|Listen/ })).toBeNull();
    });
  });
});

describe('in the call', () => {
  beforeEach(() => {
    m.state = voiceState({ ...IN_ROOM });
    m.people = peopleOf([person('me', 'you'), person('u-1', 'dropbear'), person('u-2', 'pri')], { youAreHere: true });
  });

  it('shows the header with the room, how many are here and "You\'re here"', () => {
    renderRoom();
    expect(screen.getByRole('heading', { name: 'Squad Up' })).toBeInTheDocument();
    expect(screen.getByText('3 here')).toBeInTheDocument();
    expect(screen.getByText("You're here")).toBeInTheDocument();
  });

  it("shows the local connection's quality in the header", () => {
    const localParticipant = { connectionQuality: 'good', on: vi.fn(), off: vi.fn() };
    m.state = {
      ...voiceState({ ...IN_ROOM }),
      room: { state: 'connected', localParticipant, on: vi.fn(), off: vi.fn() },
    };
    renderRoom();
    expect(screen.getByTestId('lounge-connection-quality')).toHaveAttribute('data-bars', '2');
    expect(screen.getByRole('button', { name: 'Connection: Good' })).toBeInTheDocument();
  });

  it('leaving the stage detaches every <video> it attached; the watch state is unchanged', () => {
    const share = track();
    const cam = track();
    m.remote = {
      tiles: [
        fakeTile({ watched: true, track: share }),
        fakeTile({ id: 'u-2:camera', identity: 'u-2', name: 'pri', kind: 'camera', watched: true, track: cam }),
      ],
    };
    const { unmount } = renderRoom();
    expect(share.attach).toHaveBeenCalledTimes(1);
    expect(cam.attach).toHaveBeenCalledTimes(1);
    expect(document.querySelectorAll('video')).toHaveLength(2);
    unmount();
    expect(share.detach).toHaveBeenCalledTimes(1);
    expect(share.detach).toHaveBeenCalledWith(share.attach.mock.calls[0][0]);
    expect(cam.detach).toHaveBeenCalledTimes(1);
    expect(m.watch).not.toHaveBeenCalled();
    expect(m.stopWatchingTile).not.toHaveBeenCalled();
    expect(m.stopWatching).not.toHaveBeenCalled();
  });

  it('your own camera attaches the local track and detaches on unmount, never stopping it', () => {
    const mine = track();
    m.localCamera = mine;
    const { unmount } = renderRoom();
    expect(mine.attach).toHaveBeenCalledTimes(1);
    const video = mine.attach.mock.calls[0][0] as HTMLVideoElement;
    expect(getComputedStyle(video).transform).toBe('scaleX(-1)');
    unmount();
    expect(mine.detach).toHaveBeenCalledWith(video);
    expect(mine.stop).not.toHaveBeenCalled();
  });

  it('offers a share with a Watch action; watching it leaves the grid as it is', async () => {
    m.people = peopleOf([person('me', 'you'), person('u-drop', 'dropbear')], { youAreHere: true });
    m.remote = { tiles: [fakeTile({ watched: false })] };
    const { user } = renderRoom();
    await user.click(screen.getByRole('button', { name: "Watch dropbear's screen" }));
    expect(m.watch).toHaveBeenCalledWith({ identity: 'u-drop', kind: 'screen' });
    // A share never changes the layout.
    expect(screen.queryByTestId('lounge-room-strip')).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Grid layout' })).toHaveAttribute('aria-pressed', 'true');
  });

  it("offers a published camera you aren't watching on the person's avatar, and Watch subscribes it", async () => {
    m.people = peopleOf([person('me', 'you'), person('u-2', 'pri')], { youAreHere: true });
    // stageTiles turns an unwatched published camera into an avatar tile with `offered: true`.
    m.remote = { tiles: [fakeTile({ id: 'u-2:camera', identity: 'u-2', name: 'pri', kind: 'camera', watched: false })] };
    const { user } = renderRoom();
    await user.click(screen.getByRole('button', { name: "Watch pri's camera" }));
    expect(m.watch).toHaveBeenCalledWith({ identity: 'u-2', kind: 'camera' });
  });

  it('a watched strip tile is pressable and sets the focus; the focused one has Stop watching', async () => {
    const share = track();
    const cam = track();
    m.remote = {
      tiles: [
        fakeTile({ watched: true, track: share }),
        fakeTile({ id: 'u-2:camera', identity: 'u-2', name: 'pri', kind: 'camera', watched: true, track: cam }),
      ],
    };
    const { user } = renderRoom();
    await user.click(screen.getByRole('button', { name: 'Sidebar layout' }));
    // The share is large by default; pri's camera is in the strip.
    const strip = screen.getByTestId('lounge-room-strip');
    await user.click(within(strip).getByRole('button', { name: 'Show pri on stage' }));
    // Now pri's camera is on stage with Stop watching, and the share moved to the strip.
    await user.click(within(screen.getByTestId('lounge-room-stage')).getByRole('button', { name: 'Stop watching' }));
    expect(m.stopWatchingTile).toHaveBeenCalledWith({ identity: 'u-2', kind: 'camera' });
  });

  it('remembers a layout button for the next call, but not a click on a tile', async () => {
    m.people = peopleOf([person('me', 'you'), person('u-drop', 'dropbear')], { youAreHere: true });
    m.remote = { tiles: [fakeTile({ watched: true, track: track() })] };
    const first = renderRoom();
    // A click on a tile spotlights it, without changing what is remembered.
    await first.user.click(screen.getByRole('button', { name: 'Show dropbear on stage' }));
    expect(screen.getByRole('button', { name: 'Spotlight layout' })).toHaveAttribute('aria-pressed', 'true');
    first.unmount();
    keepCallViewFor(null); // a new call
    const second = renderRoom();
    expect(screen.getByRole('button', { name: 'Grid layout' })).toHaveAttribute('aria-pressed', 'true');
    await second.user.click(screen.getByRole('button', { name: 'Sidebar layout' }));
    second.unmount();
    keepCallViewFor(null);
    renderRoom();
    expect(screen.getByRole('button', { name: 'Sidebar layout' })).toHaveAttribute('aria-pressed', 'true');
    expect(screen.getByTestId('lounge-room-strip')).toBeInTheDocument();
  });

  it('a click on the large picture of a watched share goes back to the grid', async () => {
    m.people = peopleOf([person('me', 'you'), person('u-drop', 'dropbear')], { youAreHere: true });
    m.remote = { tiles: [fakeTile({ watched: true, track: track() })] };
    const { user } = renderRoom();
    await user.click(screen.getByRole('button', { name: 'Show dropbear on stage' }));
    const stage = screen.getByTestId('lounge-room-stage');
    await user.click(within(stage).getByRole('group', { name: "dropbear's screen" }));
    expect(screen.getByRole('button', { name: 'Grid layout' })).toHaveAttribute('aria-pressed', 'true');
  });

  it('spotlight names an unwatched share with Watch and Dismiss', async () => {
    m.people = peopleOf([person('me', 'you'), person('u-drop', 'dropbear')], { youAreHere: true });
    m.remote = { tiles: [fakeTile({ watched: false })] };
    const { user } = renderRoom();
    await user.click(screen.getByRole('button', { name: 'Spotlight layout' }));
    expect(screen.getByText('dropbear is sharing their screen')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: "Watch dropbear's screen" }));
    expect(m.watch).toHaveBeenCalledWith({ identity: 'u-drop', kind: 'screen' });
  });

  it('a DM call you are alone in shows who is being called, whatever layout was chosen', () => {
    localStorage.setItem(VOICE_SETTINGS_STORAGE_KEY, JSON.stringify({ callLayout: 'sidebar' }));
    const people = peopleOf([person('me', 'you')], { youAreHere: true });
    m.people = people;
    m.absent = absentTiles([{ id: 'u-9', name: 'bob', avatarFileId: null }], people, 'me', true);
    renderRoom();
    expect(screen.getByRole('group', { name: 'bob, calling' })).toBeInTheDocument();
    expect(screen.getByRole('group', { name: 'you' })).toBeInTheDocument();
  });

  it('Watch on a camera in the column makes the camera large once its picture arrives', async () => {
    m.people = peopleOf([person('me', 'you'), person('u-drop', 'dropbear'), person('u-2', 'pri')], { youAreHere: true });
    const share = fakeTile({ watched: true, track: track() });
    const camera = { id: 'u-2:camera', identity: 'u-2', name: 'pri', kind: 'camera' as const };
    m.remote = { tiles: [share, fakeTile({ ...camera, watched: false })] };
    const view = renderRoom();
    await view.user.click(screen.getByRole('button', { name: 'Sidebar layout' }));
    await view.user.click(screen.getByRole('button', { name: "Watch pri's camera" }));
    // The picture arrives.
    m.remote = { tiles: [share, fakeTile({ ...camera, watched: true, track: track() })] };
    view.rerender(roomTree());
    expect(within(screen.getByTestId('lounge-room-stage')).getByRole('group', { name: 'pri' })).toBeInTheDocument();
  });

  it('the large watched share has Stop watching in its corner, not over the middle of the picture', async () => {
    m.people = peopleOf([person('me', 'you'), person('u-drop', 'dropbear')], { youAreHere: true });
    m.remote = { tiles: [fakeTile({ watched: true, track: track() })] };
    const { user } = renderRoom();
    await user.click(screen.getByRole('button', { name: 'Spotlight layout' }));
    const stop = screen.getByRole('button', { name: 'Stop watching' });
    expect(stop.closest('[data-kit-reveal]')).not.toBeNull();
    await user.click(stop);
    expect(m.stopWatchingTile).toHaveBeenCalledWith({ identity: 'u-drop', kind: 'screen' });
  });

  describe('the keyboard keeps its place', () => {
    beforeEach(() => {
      m.people = peopleOf([person('me', 'you'), person('u-drop', 'dropbear'), person('u-2', 'pri')], { youAreHere: true });
      m.remote = {
        tiles: [
          fakeTile({ watched: true, track: track() }),
          fakeTile({ id: 'u-2:camera', identity: 'u-2', name: 'pri', kind: 'camera', watched: true, track: track() }),
        ],
      };
    });

    const inStage = () => screen.getByTestId('lounge-room-stage');

    it('on a share pressed in the grid: the focus goes with it to the large place', async () => {
      const { user } = renderRoom();
      screen.getByRole('button', { name: 'Show dropbear on stage' }).focus();
      await user.keyboard('{Enter}');
      expect(document.activeElement).not.toBe(document.body);
      expect(document.activeElement).toBe(within(inStage()).getByRole('group', { name: "dropbear's screen" }));
    });

    it('on a column tile pressed: the focus goes with it', async () => {
      const { user } = renderRoom();
      await user.click(screen.getByRole('button', { name: 'Sidebar layout' }));
      within(screen.getByTestId('lounge-room-strip')).getByRole('button', { name: 'Show pri on stage' }).focus();
      await user.keyboard('{Enter}');
      expect(document.activeElement).toBe(within(inStage()).getByRole('group', { name: 'pri' }));
    });

    it('a mouse click moves no focus', async () => {
      const { user } = renderRoom();
      await user.click(screen.getByRole('button', { name: 'Show dropbear on stage' }));
      expect(document.activeElement).toBe(document.body);
    });
  });

  describe('dismissed shares', () => {
    const share = (id: string, name: string) =>
      fakeTile({ id: `${id}:screen`, identity: id, name, watched: false });

    beforeEach(() => {
      m.people = peopleOf([person('me', 'you'), person('u-drop', 'dropbear'), person('u-2', 'pri')], { youAreHere: true });
      m.remote = { tiles: [share('u-drop', 'dropbear'), share('u-2', 'pri')] };
    });

    const dismiss = () => screen.getByRole('button', { name: "Dismiss dropbear's screen share" });
    const row = () => screen.queryByText('dropbear is sharing their screen');

    it('the keyboard goes to the next row, then to the large tile', async () => {
      const { user } = renderRoom();
      await user.click(screen.getByRole('button', { name: 'Spotlight layout' }));
      dismiss().focus();
      await user.keyboard('{Enter}');
      expect(document.activeElement).toBe(screen.getByRole('button', { name: "Watch pri's screen" }));
      screen.getByRole('button', { name: "Dismiss pri's screen share" }).focus();
      await user.keyboard('{Enter}');
      expect(screen.getByTestId('lounge-room-stage').contains(document.activeElement)).toBe(true);
    });

    it('is offered again when the person shares again', async () => {
      const view = renderRoom();
      await view.user.click(screen.getByRole('button', { name: 'Spotlight layout' }));
      await view.user.click(dismiss());
      expect(row()).not.toBeInTheDocument();
      m.remote = { tiles: [share('u-2', 'pri')] };
      view.rerender(roomTree());
      m.remote = { tiles: [share('u-drop', 'dropbear'), share('u-2', 'pri')] };
      view.rerender(roomTree());
      expect(row()).toBeInTheDocument();
    });

    it('the view and the dismissals last the call, across leaving the screen', async () => {
      const first = renderRoom();
      await first.user.click(screen.getByRole('button', { name: 'Spotlight layout' }));
      await first.user.click(dismiss());
      first.unmount();
      renderRoom();
      expect(screen.getByRole('button', { name: 'Spotlight layout' })).toHaveAttribute('aria-pressed', 'true');
      expect(row()).not.toBeInTheDocument();
    });
  });

  it('marks deafened and server-muted people on their tiles', () => {
    m.people = peopleOf(
      [person('me', 'you'), person('u-1', 'dropbear', { deafened: true }), person('u-2', 'pri', { serverMuted: true })],
      { youAreHere: true },
    );
    renderRoom();
    const stage = screen.getByTestId('lounge-room-stage');
    expect(within(stage).getByLabelText('Deafened')).toBeInTheDocument();
    expect(within(stage).getByLabelText('Server muted')).toBeInTheDocument();
  });

  describe('the controls', () => {
    it('are mic, Deafen, camera, share, the soundboard, voice settings and Leave', async () => {
      const { user } = renderRoom();
      const controls = screen.getByTestId('lounge-room-controls');
      expect(within(controls).getByRole('button', { name: 'Mute' })).toBeInTheDocument();
      expect(within(controls).getByRole('button', { name: 'Deafen' })).toBeInTheDocument();
      expect(within(controls).getByRole('button', { name: 'Turn camera on' })).toBeInTheDocument();
      expect(within(controls).getByRole('button', { name: 'Share your screen' })).toBeInTheDocument();
      expect(within(controls).getByRole('button', { name: 'Open soundboard' })).toBeInTheDocument();
      expect(within(controls).getByRole('button', { name: 'Voice settings' })).toBeInTheDocument();
      await user.click(within(controls).getByRole('button', { name: 'Turn camera on' }));
      expect(m.toggleVideo).toHaveBeenCalledTimes(1);
      await user.click(within(controls).getByRole('button', { name: 'Share your screen' }));
      expect(m.toggleScreenShare).toHaveBeenCalledTimes(1);
    });

    it('Leave leaves; during a reconnect it is the bar\'s cancel', async () => {
      const leave = vi.fn();
      const cancel = vi.fn();
      m.model = fakeCallBarModel({ actions: { leave, cancel } });
      const first = renderRoom();
      await first.user.click(screen.getByRole('button', { name: 'Leave call' }));
      expect(leave).toHaveBeenCalledTimes(1);
      first.unmount();
      m.state = voiceState({ ...IN_ROOM, reconnect: { attempt: 1, maxAttempts: 5, nextRetryAt: 0 } });
      m.model = fakeCallBarModel({ phase: 'reconnecting', reconnectAttempt: 1, actions: { leave, cancel } });
      const second = renderRoom();
      expect(screen.getByText('Reconnecting (1)…')).toBeInTheDocument();
      await second.user.click(screen.getByRole('button', { name: 'Leave call' }));
      expect(cancel).toHaveBeenCalledTimes(1);
      expect(leave).toHaveBeenCalledTimes(1);
    });

    it('hides Share without getDisplayMedia', () => {
      setDisplayMedia(false);
      renderRoom();
      expect(screen.queryByRole('button', { name: /Share your screen|Stop sharing/ })).toBeNull();
      expect(screen.getByRole('button', { name: 'Turn camera on' })).toBeInTheDocument();
    });

    it('hides Share without canShare', () => {
      m.publish = { canVideo: true, canShare: false };
      renderRoom();
      expect(screen.queryByRole('button', { name: /Share your screen|Stop sharing/ })).toBeNull();
    });

    it('hides Camera without canVideo', () => {
      m.publish = { canVideo: false, canShare: true };
      renderRoom();
      expect(screen.queryByRole('button', { name: /Turn camera/ })).toBeNull();
      expect(screen.getByRole('button', { name: 'Share your screen' })).toBeInTheDocument();
      // The share says what it can cost, before it is started.
      expect(screen.getByRole('button', { name: 'Share your screen' })).toHaveAccessibleDescription(
        'Share your screen. Sharing usually uses about 11 Mbps of your upload.',
      );
    });
  });

  it('the controls register only in your call', () => {
    const unregister = vi.fn();
    const register = vi.fn(() => unregister);
    const inCall = renderRoom({ registerCallControls: register });
    expect(register).toHaveBeenCalledTimes(1);
    inCall.unmount();
    expect(unregister).toHaveBeenCalledTimes(1);

    register.mockClear();
    m.state = voiceState({ isConnected: true, currentChannelId: 'vc-9', channelName: 'Movie Night' });
    renderRoom({ registerCallControls: register });
    expect(screen.getByTestId('lounge-room-prejoin')).toBeInTheDocument();
    expect(register).not.toHaveBeenCalled();
  });

  it('the People Sheet opens, lists people with their marks, and Escape closes it', async () => {
    m.people = peopleOf(
      [person('me', 'you'), person('u-1', 'dropbear', { deafened: true }), person('u-2', 'pri', { serverMuted: true })],
      { youAreHere: true, speaking: new Set(['u-1']) },
    );
    const { user } = renderRoom();
    expect(screen.queryByRole('dialog', { name: 'People' })).toBeNull();
    await user.click(screen.getByRole('button', { name: 'Show people, 3' }));
    const sheet = await screen.findByRole('dialog', { name: 'People' });
    expect(within(sheet).getAllByRole('listitem')).toHaveLength(3);
    const drop = within(sheet).getByText('dropbear').closest('li') as HTMLElement;
    expect(within(drop).getByLabelText('Deafened')).toBeInTheDocument();
    expect(within(drop).getByText('Speaking')).toBeInTheDocument();
    expect(within(within(sheet).getByText('pri').closest('li') as HTMLElement).getByLabelText('Server muted')).toBeInTheDocument();
    await user.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'People' })).toBeNull());
  });
});

describe('leaving without joining', () => {
  it('a phone has a way back to the community; a wide window does not need one', async () => {
    const viewport = mockViewport(WIDTH.wide);
    renderRoom();
    expect(screen.queryByRole('button', { name: 'Back to the community' })).toBeNull();
    await viewport.setWidth(WIDTH.phone);
    expect(screen.getByRole('button', { name: 'Back to the community' })).toBeInTheDocument();
  });
});
