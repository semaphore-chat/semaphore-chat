/**
 * One failed join, one notice: a Join pressed on the community island's voice room opens the room's stage and,
 * when the join fails, leaves you on its pre-join — with exactly one visible notice in the Lounge (the call
 * slot's voice notice, with Retry) and no toast. The island and the call slot are rendered inside the kit's
 * AppFrame (which owns the toast region), over the real join (`useJoinVoiceRoom`), the real stage
 * (`screens/room/VoiceRoom`) and the real notice (`useVoiceNotice`); the voice connection is a fake whose join
 * records the failure in the voice state, as the classic join path does.
 */
import { afterEach, beforeEach, describe, expect, it, vi, type MockInstance } from 'vitest';
import { act, screen, waitFor, within } from '@testing-library/react';
import { MemoryRouter, Route, Routes, useLocation, useParams } from 'react-router-dom';
import { VoiceFailureKind, VoiceSessionType } from '../../../contexts/VoiceContext';

const m = vi.hoisted(() => ({
  state: {} as Record<string, unknown>,
  rerender: () => {},
  channel: {
    id: 'vc-squad',
    name: 'Squad Up',
    communityId: 'c-1',
    type: 'VOICE',
    isPrivate: false,
    createdAt: '2026-01-01T00:00:00.000Z',
  } as unknown,
}));

const joinVoiceChannel = vi.fn();
vi.mock('../../../hooks/useVoiceConnection', () => ({
  useVoiceConnection: () => ({ state: m.state, actions: { joinVoiceChannel, leaveVoiceChannel: vi.fn() } }),
}));
vi.mock('../../../contexts/VoiceContext', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../../../contexts/VoiceContext')>()),
  useVoiceDispatch: () => ({ dispatch: vi.fn() }),
  useVoice: () => m.state,
}));
// Out of a call: the slot shows the notice (or nothing); the bar's model is null.
vi.mock('../../../data/callBar', () => ({ useCallBarModel: () => null }));
vi.mock('../../../data/callVideo', () => ({ useCallVideo: () => null }));
vi.mock('../../../data/touchFirst', () => ({ useTouchFirst: () => false }));
vi.mock('../../../data/voiceRoom', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../../../data/voiceRoom')>()),
  useVoiceRoomPeople: () => ({ people: [], speaking: new Set(), youAreHere: false, count: 0 }),
}));
vi.mock('../../../hooks/useChannelPermissions', () => ({ useChannelPermissions: () => ({ can: () => true }) }));
vi.mock('../../../hooks/useLocalMediaState', () => ({
  useLocalMediaState: () => ({ isCameraEnabled: false, isScreenShareEnabled: false, isMicrophoneEnabled: false, videoTrack: null }),
}));
vi.mock('../../../hooks/useCurrentUser', () => ({ useCurrentUser: () => ({ user: { id: 'me' } }) }));
vi.mock('../../../hooks/useAuthenticatedImage', () => ({ useAuthenticatedImage: () => ({ blobUrl: null }) }));
vi.mock('../../../hooks/useSound', () => ({ playSound: vi.fn(), Sounds: { error: 'error' } }));
vi.mock('../../../shell/lounge/screens/chat/channelTitle', () => ({
  useRouteChannel: () => ({ channel: m.channel, loaded: true, status: 'success', error: null, refetch: () => {} }),
}));
vi.mock('../../../utils/logger', () => ({
  logger: { dev: vi.fn(), info: vi.fn(), warn: vi.fn(), error: vi.fn(), debug: vi.fn() },
}));

import { AppFrame } from '../../../kit';
import { ShellCall } from '../../../shell/lounge/pieces/call/ShellCall';
import { VoiceRoomCardConnected } from '../../../shell/lounge/pieces/community/VoiceRoomCard';
import VoiceRoom from '../../../shell/lounge/screens/room/VoiceRoom';
import { renderWithKit } from '../../test-utils/renderWithKit';
import { createChannel } from '../../test-utils';

const squad = createChannel({ id: 'vc-squad', name: 'Squad Up', type: 'VOICE', communityId: 'c-1', createdAt: '2026-01-01T00:00:00.000Z' });

let location = '';
function LocationProbe(): null {
  location = useLocation().pathname;
  return null;
}

function StageRoute() {
  const params = useParams();
  return <VoiceRoom params={params} />;
}

/** The community home (the card and the call slot) and the room's stage, both with the frame's call slot. */
function Lounge() {
  return (
    <MemoryRouter initialEntries={['/community/c-1']}>
      <AppFrame>
        <Routes>
          <Route
            path="/community/:communityId"
            element={
              <>
                <VoiceRoomCardConnected room={squad} communityId="c-1" />
                <ShellCall />
              </>
            }
          />
          <Route
            path="/community/:communityId/channel/:channelId"
            element={
              <>
                <StageRoute />
                <ShellCall />
              </>
            }
          />
        </Routes>
        <LocationProbe />
      </AppFrame>
    </MemoryRouter>
  );
}

let consoleError: MockInstance;
beforeEach(() => {
  vi.clearAllMocks();
  consoleError = vi.spyOn(console, 'error');
  location = '';
  m.state = {
    isConnected: false,
    isConnecting: false,
    contextType: VoiceSessionType.Channel,
    currentChannelId: null,
    connectingChannelId: null,
    currentDmGroupId: null,
    joinFailure: null,
    lastEnded: null,
  };
});
afterEach(() => {
  expect(consoleError).not.toHaveBeenCalled();
  consoleError.mockRestore();
});

describe('a failed join in the Lounge', () => {
  it("lands on the room's stage pre-join with exactly one notice (the call slot) and no toast", async () => {
    const view = renderWithKit(<Lounge />);
    // The classic join records the failure in the voice state, then rejects.
    joinVoiceChannel.mockImplementation(async () => {
      m.state = {
        ...m.state,
        joinFailure: {
          kind: VoiceFailureKind.ServerUnreachable,
          at: 1,
          target: { type: 'channel', channelId: 'vc-squad', channelName: 'Squad Up', communityId: 'c-1', isPrivate: false, createdAt: '2026-01-01T00:00:00.000Z' },
        },
      };
      throw new Error('503');
    });
    await view.user.click(screen.getByRole('button', { name: 'Join Squad Up' }));
    await waitFor(() => expect(joinVoiceChannel).toHaveBeenCalledTimes(1));
    await act(async () => {});

    // The card's Join opened the stage at once; the failed join left it on the room's pre-join.
    expect(location).toBe('/community/c-1/channel/vc-squad');
    expect(await screen.findByTestId('lounge-room-prejoin')).toBeInTheDocument();
    expect(screen.queryByTestId('lounge-room-stage')).toBeNull();
    const joinRoom = screen.getByRole('button', { name: 'Join room' });
    expect(joinRoom).toBeEnabled();
    expect(joinRoom).not.toHaveAttribute('aria-busy');

    const notices = screen.getAllByTestId('lounge-voice-notice');
    expect(notices).toHaveLength(1);
    expect(within(notices[0]).getByRole('alert')).toHaveTextContent("Can't reach the voice server");
    const retry = within(notices[0]).getByRole('button', { name: 'Retry' });
    // No toast, and the failure's words appear once on the page.
    expect(screen.queryByRole('region', { name: 'Notifications' })).toBeNull();
    expect(screen.getAllByText("Can't reach the voice server")).toHaveLength(1);
    expect(screen.queryByRole('button', { name: 'Try again' })).toBeNull();

    // Retry joins.
    joinVoiceChannel.mockResolvedValue(undefined);
    await view.user.click(retry);
    await waitFor(() => expect(joinVoiceChannel).toHaveBeenCalledTimes(2));
    expect(joinVoiceChannel).toHaveBeenLastCalledWith('vc-squad', 'Squad Up', 'c-1', false, '2026-01-01T00:00:00.000Z');
    expect(location).toBe('/community/c-1/channel/vc-squad');
  });
});
