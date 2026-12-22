/**
 * Where a soundboard sound shows (#1309): the classic board when you may not play, and the badge on the classic and
 * Lounge tiles, fed by the real `soundEvents`.
 */
import { describe, it, expect, vi, beforeAll, beforeEach, afterEach } from 'vitest';
import { act, screen } from '@testing-library/react';
import { renderWithProviders } from '../test-utils';
import { renderWithKit } from '../test-utils/renderWithKit';
import { soundEvents } from '../../features/voice/soundEventPlayer';
import { SoundboardButton } from '../../components/Voice/SoundboardButton';
import VideoTile, { type VideoTileProps } from '../../components/Voice/VideoTile';
import { RoomTile } from '../../shell/lounge/screens/room/RoomTile';
import type { StageTile } from '../../data/voiceStage';

const voice = vi.hoisted(() => ({ isDeafened: false, isServerMuted: false, canSpeak: true, stop: vi.fn() }));
vi.mock('../../contexts/VoiceContext', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../../contexts/VoiceContext')>()),
  useVoice: () => voice,
}));
vi.mock('../../hooks/useVoicePublishPermissions', () => ({
  useVoicePublishPermissions: () => ({ canSpeak: voice.canSpeak, speakBlockedReason: 'You may not speak here.' }),
}));
vi.mock('../../hooks/useVoiceConnection', () => ({
  useVoiceConnection: () => ({ actions: { stopSoundboard: voice.stop } }),
}));
vi.mock('../../hooks/useSpeaking', () => ({ useSpeaking: () => ({ isSpeaking: () => false }) }));
vi.mock('../../hooks/useAuthenticatedImage', () => ({ useAuthenticatedImage: () => ({ blobUrl: null }) }));
vi.mock('../../components/Common/UserAvatar', () => ({ default: () => <div /> }));
vi.mock('../../components/Voice/ScreenShareVolumeControl', () => ({ default: () => null }));
vi.mock('@tanstack/react-query', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@tanstack/react-query')>()),
  useQuery: () => ({ data: [{ id: 's-1', fileId: 'f-1', name: 'Airhorn', emoji: null }], isLoading: false }),
}));

beforeAll(() => {
  vi.spyOn(HTMLMediaElement.prototype, 'play').mockResolvedValue();
});

const play = (userId: string) => ({
  playId: `p-${userId}`,
  channelId: 'room',
  communityId: 'c-1',
  userId,
  soundId: 's-1',
  fileId: 'f-1',
  name: 'Airhorn',
  emoji: null,
  carrier: 'track' as const,
});

beforeEach(() => {
  Object.assign(voice, { isDeafened: false, isServerMuted: false, canSpeak: true });
  soundEvents.setCall('room', 'c-1', 'me');
});
afterEach(() => act(() => soundEvents.stopAll()));

describe('the classic board', () => {
  it.each([
    [{ isServerMuted: true, canSpeak: false, isDeafened: true }, "A moderator muted you, so you can't play sounds."],
    [{ canSpeak: false, isDeafened: true }, 'You may not speak here.'],
    [{ isDeafened: true }, 'Undeafen to play sounds.'],
  ])('says why it is off (%o) and disables the sounds', async (state, reason) => {
    Object.assign(voice, state);
    const { user } = renderWithProviders(<SoundboardButton communityId="c-1" onPlay={vi.fn()} />);
    await user.click(screen.getByRole('button', { name: 'Open soundboard' }));
    expect(screen.getByText(reason)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /Airhorn/ })).toBeDisabled();
  });

  it('offers Stop for your playing sound', async () => {
    await act(async () => {
      await soundEvents.played(play('me'), { own: true, track: { ended: new Promise(() => undefined), stop: vi.fn() } });
    });
    const { user } = renderWithProviders(<SoundboardButton communityId="c-1" onPlay={vi.fn()} />);
    await user.click(screen.getByRole('button', { name: 'Open soundboard' }));
    await user.click(screen.getByRole('button', { name: 'Stop Airhorn' }));
    expect(voice.stop).toHaveBeenCalled();
  });
});

describe('the classic tile badge', () => {
  const camera = { source: 'camera', isMuted: false, track: { attach: vi.fn(), detach: vi.fn() } };
  const screenShare = { ...camera, source: 'screen_share' };
  const tile = (published: object[], props: Partial<VideoTileProps>) => {
    const participant = {
      identity: 'bo',
      name: 'Bo',
      audioTrackPublications: new Map(),
      videoTrackPublications: new Map(published.map((publication, i) => [String(i), publication])),
    };
    renderWithProviders(<VideoTile {...(props as VideoTileProps)} participant={participant as never} />);
    act(() => void soundEvents.received(play('bo')));
    return screen.queryByTestId('voice-tile-sound');
  };
  const watch = vi.fn();

  it('is on an avatar tile', () => {
    expect(tile([], {})).toHaveTextContent('Airhorn');
  });
  it('is on an unwatched camera', () => {
    expect(tile([camera], { isPlaceholder: true, placeholderType: 'camera', onWatch: watch })).toHaveTextContent('Airhorn');
  });
  it('is on an unwatched screen share that is their only tile', () => {
    expect(tile([screenShare], { isPlaceholder: true, placeholderType: 'screen', onWatch: watch })).toHaveTextContent('Airhorn');
  });
  it('is on a watched screen share that is their only tile', () => {
    expect(tile([screenShare], { screenTrack: screenShare as never })).toHaveTextContent('Airhorn');
  });
  it('is left to the camera tile when they have both', () => {
    expect(tile([camera, screenShare], { screenTrack: screenShare as never })).toBeNull();
  });
  it('is left to the camera tile when both are unwatched', () => {
    expect(tile([camera, screenShare], { isPlaceholder: true, placeholderType: 'screen', onWatch: watch })).toBeNull();
  });
});

describe('the Lounge tile badge', () => {
  it('is on the person, not their shared screen', () => {
    const base = { identity: 'bo', name: 'Bo', avatarFileId: null, isLocal: false, offered: false, speaking: false, deafened: false, serverMuted: false, watched: false, track: null };
    const stage = { watch: vi.fn(), stopWatchingTile: vi.fn(), setFocus: vi.fn() };
    renderWithKit(
      <>
        <RoomTile tile={{ ...base, id: 'bo:avatar', kind: 'avatar' } as StageTile} stage={stage} />
        <RoomTile tile={{ ...base, id: 'bo:screen', kind: 'screen', offered: true } as StageTile} stage={stage} />
      </>,
    );
    act(() => void soundEvents.received(play('bo')));
    expect(screen.getByRole('group', { name: /^Bo, playing Airhorn/ })).toBeInTheDocument();
    expect(screen.getAllByTestId('media-tile-sound')).toHaveLength(1);
  });
});
