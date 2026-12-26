/**
 * The call screen's three layouts, with the desktop client's rules (`StageView` and `choose_layout` in
 * native/crates/semaphore-ui/src/voice/model.rs). Pure: no React, no storage.
 *
 * - `grid`: everyone the same size. The default; a share never changes it.
 * - `sidebar`: one picture large, the rest in a column beside it.
 * - `spotlight`: one picture alone.
 */
import type { StageTile } from './voiceStage';

export const CALL_LAYOUTS = ['grid', 'sidebar', 'spotlight'] as const;
export type CallLayout = (typeof CALL_LAYOUTS)[number];

/** A stored value, or `grid` for none and for one this build does not know. */
export function toCallLayout(value: unknown): CallLayout {
  return CALL_LAYOUTS.find((layout) => layout === value) ?? 'grid';
}

/** What one call shows: the layout now, the large tile in Sidebar and the tile alone in Spotlight. */
export interface CallView {
  mode: CallLayout;
  pinned: string | null;
  spotlit: string | null;
}

/** A new call's view: the layout last chosen, nothing pinned. */
export function startView(layout: CallLayout): CallView {
  return { mode: layout, pinned: null, spotlit: null };
}

/** A layout button. */
export function chooseLayout(view: CallView, mode: CallLayout): CallView {
  return { ...view, mode, spotlit: mode === 'spotlight' ? view.spotlit : null };
}

/** A click on a tile in Sidebar's strip: it goes large, or, if it already is pinned, the pin goes. */
export function togglePin(view: CallView, id: string): CallView {
  return view.pinned === id ? { ...view, pinned: null } : { ...view, pinned: id, mode: 'sidebar' };
}

/** Watching a stream from Sidebar's strip: it goes large (never toggled off). */
export function pinTile(view: CallView, id: string): CallView {
  return { ...view, pinned: id, mode: 'sidebar' };
}

/** A click on a tile in Grid, or on the large one: it alone; again, back to the layout last chosen. */
export function toggleSpotlight(view: CallView, id: string, chosen: CallLayout): CallView {
  if (view.mode === 'spotlight' && view.spotlit === id) {
    return { ...view, spotlit: null, mode: chosen === 'spotlight' ? 'grid' : chosen };
  }
  return { ...view, spotlit: id, mode: 'spotlight' };
}

/** Watch on a row over Spotlight: that share, alone. */
export function watchInSpotlight(view: CallView, id: string): CallView {
  return { ...view, spotlit: id, mode: 'spotlight' };
}

/** A tile with a picture or a person to show large: not an unwatched stream, and not someone who is not here. */
export function canBeLarge(tile: StageTile): boolean {
  return !tile.offered && tile.kind !== 'absent';
}

/** Which tile is large when none was chosen: another's screen, camera, then avatar; then yours, your screen last. */
function defaultLarge(tiles: readonly StageTile[]): StageTile | undefined {
  const rank = (tile: StageTile) => {
    if (tile.isLocal) return tile.kind === 'screen' ? 4 : 3;
    if (tile.kind === 'screen') return 0;
    return tile.kind === 'camera' ? 1 : 2;
  };
  // A stable sort: the first of its kind.
  return tiles.filter(canBeLarge).sort((a, b) => rank(a) - rank(b))[0];
}

export type Arrangement =
  | { layout: 'grid' }
  | { layout: 'sidebar' | 'spotlight'; main: StageTile; rest: StageTile[] };

/**
 * Where the tiles go. A chosen tile that has gone (the share ended, they left) gives the large place to the
 * default, and takes it back if it returns; with nothing that can be large, the grid. `rest` never holds
 * absent members: they are grid pieces only.
 */
export function arrange(tiles: readonly StageTile[], view: CallView): Arrangement {
  if (view.mode === 'grid') return { layout: 'grid' };
  const chosen = view.mode === 'sidebar' ? view.pinned : view.spotlit;
  const main = tiles.find((tile) => tile.id === chosen && canBeLarge(tile)) ?? defaultLarge(tiles);
  if (main === undefined) return { layout: 'grid' };
  return {
    layout: view.mode,
    main,
    rest: tiles.filter((tile) => tile.id !== main.id && tile.kind !== 'absent'),
  };
}

/** The layout buttons are pointless when you are alone and nothing is shared. */
export function offersLayouts(tiles: readonly StageTile[], peopleCount: number): boolean {
  return peopleCount > 1 || tiles.some((tile) => tile.kind === 'screen');
}
