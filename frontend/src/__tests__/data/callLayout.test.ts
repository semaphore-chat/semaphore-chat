import { describe, expect, it } from 'vitest';
import {
  arrange,
  chooseLayout,
  offersLayouts,
  pinTile,
  startView,
  toCallLayout,
  togglePin,
  toggleSpotlight,
  watchInSpotlight,
} from '../../data/callLayout';
import type { StageTile } from '../../data/voiceStage';

const tile = (id: string, over: Partial<StageTile> = {}): StageTile => ({
  id,
  kind: 'avatar',
  identity: id,
  name: id,
  avatarFileId: null,
  isLocal: false,
  watched: false,
  offered: false,
  track: null,
  speaking: false,
  deafened: false,
  serverMuted: false,
  ...over,
});

const share = tile('a:screen', { kind: 'screen' });
const camera = tile('b:camera', { kind: 'camera' });
const avatar = tile('c:avatar');
const offered = tile('d:screen', { kind: 'screen', offered: true });
const absent = tile('e:absent', { kind: 'absent' });
const mine = tile('me:avatar', { isLocal: true });
const myShare = tile('me:screen', { kind: 'screen', isLocal: true });

const mainOf = (tiles: StageTile[], view = chooseLayout(startView('grid'), 'sidebar')) => {
  const arranged = arrange(tiles, view);
  return arranged.layout === 'grid' ? null : arranged.main.id;
};

describe('call layouts', () => {
  it('reads a stored layout, and falls back to the grid', () => {
    expect(toCallLayout('sidebar')).toBe('sidebar');
    expect(toCallLayout('spotlight')).toBe('spotlight');
    expect(toCallLayout('mosaic')).toBe('grid');
    expect(toCallLayout(undefined)).toBe('grid');
  });

  it('keeps the grid whatever is shared', () => {
    expect(arrange([share, avatar], startView('grid'))).toEqual({ layout: 'grid' });
  });

  it('puts another’s screen large first, then camera, avatar, yourself, and your own screen last', () => {
    expect(mainOf([mine, avatar, camera, share])).toBe('a:screen');
    expect(mainOf([mine, avatar, camera])).toBe('b:camera');
    expect(mainOf([myShare, mine, avatar])).toBe('c:avatar');
    expect(mainOf([myShare, mine])).toBe('me:avatar');
    expect(mainOf([myShare])).toBe('me:screen');
  });

  it('never puts an unwatched stream or an absent member large', () => {
    expect(mainOf([offered, absent, mine])).toBe('me:avatar');
    expect(arrange([offered, absent], startView('spotlight'))).toEqual({ layout: 'grid' });
  });

  it('lists the other tiles beside the large one, without absent members', () => {
    const arranged = arrange([share, offered, absent, mine], startView('sidebar'));
    expect(arranged).toEqual({ layout: 'sidebar', main: share, rest: [offered, mine] });
  });

  it('gives the large place to the default when the chosen share ends, and takes it back if it returns', () => {
    for (const view of [togglePin(startView('grid'), 'me:screen'), toggleSpotlight(startView('grid'), 'me:screen', 'grid')]) {
      expect(mainOf([share, myShare], view)).toBe('me:screen');
      expect(mainOf([share, mine], view)).toBe('a:screen');
      expect(mainOf([share, myShare], view)).toBe('me:screen');
    }
  });

  it('spotlights a clicked tile, and a second click goes back to the layout last chosen', () => {
    for (const [chosen, back] of [['grid', 'grid'], ['sidebar', 'sidebar'], ['spotlight', 'grid']] as const) {
      const spotlit = toggleSpotlight(startView(chosen), 'x', chosen);
      expect(spotlit).toMatchObject({ mode: 'spotlight', spotlit: 'x' });
      expect(toggleSpotlight(spotlit, 'x', chosen)).toMatchObject({ mode: back, spotlit: null });
    }
  });

  it('pins from the strip; pinning the pinned one again lets go; Watch never toggles off', () => {
    const pinned = togglePin(startView('sidebar'), 'x');
    expect(pinned).toMatchObject({ mode: 'sidebar', pinned: 'x' });
    expect(togglePin(pinned, 'x')).toMatchObject({ mode: 'sidebar', pinned: null });
    expect(pinTile(pinned, 'x')).toMatchObject({ pinned: 'x' });
  });

  it('forgets the spotlit tile when another layout is chosen', () => {
    const spotlit = watchInSpotlight(startView('grid'), 'x');
    expect(chooseLayout(spotlit, 'grid').spotlit).toBeNull();
    expect(chooseLayout(spotlit, 'spotlight').spotlit).toBe('x');
  });

  it('offers no layout buttons when you are alone with nothing shared', () => {
    expect(offersLayouts([mine], 1)).toBe(false);
    expect(offersLayouts([myShare, mine], 1)).toBe(true);
    expect(offersLayouts([avatar, mine], 2)).toBe(true);
  });
});
