/**
 * The share on the voice stage asks for its top layer even when the view is smaller than the share (as classic's
 * spotlight does): without it adaptiveStream sends the layer that fits the element.
 */
import { describe, expect, it, vi } from 'vitest';
import { renderWithKit } from '../../../test-utils/renderWithKit';
import { RoomTile, type RoomTileStage } from '../../../../shell/lounge/screens/room/RoomTile';
import { FOCUSED_SCREEN_SHARE_PIXEL_DENSITY } from '../../../../utils/screenShareViewQuality';
import type { StageTile } from '../../../../data/voiceStage';

vi.mock('../../../../data/soundboard', () => ({ useSoundBadge: () => undefined }));
vi.mock('../../../../shell/lounge/screens/room/RoomUserMenu', () => ({ RoomShareVolumeButton: () => null }));

const fakeTrack = () => ({
  attach: vi.fn(),
  detach: vi.fn(),
  isAdaptiveStream: true,
  adaptiveStreamSettings: {} as { pixelDensity?: number },
  updateDimensions: vi.fn(),
});

const stage: RoomTileStage = { watch: vi.fn(), stopWatchingTile: vi.fn(), setFocus: vi.fn() };

const share = (track: ReturnType<typeof fakeTrack>): StageTile => ({
  id: 'u1:screen',
  kind: 'screen',
  identity: 'u1',
  name: 'Ana',
  avatarFileId: null,
  isLocal: false,
  watched: true,
  offered: false,
  track: track as unknown as StageTile['track'],
  speaking: false,
  deafened: false,
  serverMuted: false,
});

describe('RoomTile: a screen share on stage', () => {
  it('asks for the top layer while focused, and lets adaptiveStream size it again in the strip', () => {
    const track = fakeTrack();
    const tile = share(track);
    const view = renderWithKit(<RoomTile tile={tile} stage={stage} focused />);
    expect(track.adaptiveStreamSettings.pixelDensity).toBe(FOCUSED_SCREEN_SHARE_PIXEL_DENSITY);

    view.rerender(<RoomTile tile={tile} stage={stage} />);
    expect(track.adaptiveStreamSettings.pixelDensity).toBeUndefined();
    expect(track.updateDimensions).toHaveBeenCalledTimes(2);
  });

  it('leaves a focused camera as it is', () => {
    const track = fakeTrack();
    renderWithKit(<RoomTile tile={{ ...share(track), kind: 'camera' }} stage={stage} focused />);
    expect(track.updateDimensions).not.toHaveBeenCalled();
  });
});
