/** Where a soundboard sound shows (#1309): the badge on the call's tiles, fed by the real `soundEvents`. */
import { describe, it, expect, vi, beforeAll, beforeEach, afterEach } from 'vitest';
import { act, screen } from '@testing-library/react';
import { renderWithKit } from '../test-utils/renderWithKit';
import { soundEvents } from '../../features/voice/soundEventPlayer';
import { RoomTile } from '../../shell/lounge/screens/room/RoomTile';
import type { StageTile } from '../../data/voiceStage';

vi.mock('../../hooks/useAuthenticatedImage', () => ({ useAuthenticatedImage: () => ({ blobUrl: null }) }));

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

beforeEach(() => soundEvents.setCall('room', 'c-1', 'me'));
afterEach(() => act(() => soundEvents.stopAll()));

describe('the tile badge', () => {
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
