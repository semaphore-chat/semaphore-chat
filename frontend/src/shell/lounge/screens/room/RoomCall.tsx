/**
 * The voice room while you are in it (or joining): the header (name, who is here, "You're here", the layout buttons,
 * the People button), the stage, the People Sheet and the controls. Presentational: the stage comes from
 * `useVoiceStage`, the remembered layout from the caller and the controls are a slot, so stories feed fakes.
 *
 * Layouts (`data/callLayout`, the desktop client's rules): Grid, Sidebar (one large, the rest in a column) and
 * Spotlight (one alone, with a row for a share not yet watched). On a phone there are no buttons: a watched share
 * takes the stage with the strip under it, else the grid.
 *
 * Every person has a menu: a People row's "More options" button opens it anchored there (the visible keyboard path),
 * a right-click on their tile opens it at the cursor with the tile as its opener, and the focused share's Volume
 * button is its own small popover.
 *
 * Keyboard: a tile that moves (another layout, its picture arriving) keeps the focus, as in the desktop client.
 * The view lasts the call (`data/callViewStore`), not only while this screen is open.
 *
 * Sizing: one tile alone, and the focused tile, take the biggest 16:9 box the stage holds (the stage is a size
 * container); several tiles share a grid that scrolls inside the stage rather than cutting tiles off. Strip tiles
 * are a fixed 160 px: a row scrolling sideways on a phone, Sidebar's column scrolling down elsewhere.
 */
import { useEffect, useLayoutEffect, useRef, useState, type CSSProperties, type FocusEvent, type JSX, type ReactNode } from 'react';
import { Button, Card, IconButton, ListRow, Pill, Stack, StageLayout, Text, useWidthRange, type IconName } from '../../../../kit';
import {
  arrange,
  CALL_LAYOUTS,
  canBeLarge,
  chooseLayout,
  offersLayouts,
  pinTile,
  startView,
  togglePin,
  toggleSpotlight,
  watchInSpotlight,
  type CallLayout,
} from '../../../../data/callLayout';
import { readCallView, saveCallView } from '../../../../data/callViewStore';
import type { StageTile, VoiceStage } from '../../../../data/voiceStage';
import type { VoiceRoomPerson } from '../../../../data/voiceRoom';
import { RoomPeople } from './RoomPeople';
import { RoomTile } from './RoomTile';
import { RoomUserMenu } from './RoomUserMenu';
import { CloseOnRouteChange } from '../../pieces/moderation/CloseOnRouteChange';

export interface RoomCallProps {
  name: string;
  stage: VoiceStage;
  /** The room's controls (`RoomControls`). */
  controls: ReactNode;
  /** The layout last chosen; a new call starts on it. */
  layout: CallLayout;
  /** A layout button was pressed: remember it. A click on a tile does not. */
  onLayoutChange(layout: CallLayout): void;
  /** The header's connection control (`RoomConnection`); absent in stories that do not show it. */
  connection?: ReactNode;
  /**
   * The community the room belongs to: the server-mute permission and the profile. Null in a DM call: no server mute
   * in the menu (and the controls given to it carry no soundboard).
   */
  communityId: string | null;
  /**
   * `stage` (default): the call's own screen, with the room's name as its h1. `inline`: a call inside a conversation
   * (a DM call under its header): no h1, since the conversation's header names the call, and a compact header row.
   */
  variant?: 'stage' | 'inline';
  /** Inline: buttons at the end of the header row, before People (the size toggles). */
  headerActions?: ReactNode;
  /** Start with the People Sheet open (stories). */
  peopleOpen?: boolean;
  /** The call's place (`data/callViewStore`): its view is kept while the call lasts. Absent: only while shown. */
  callKey?: string;
}

/** A tile's name for the focus: the same before and after its picture arrives. */
const tileKey = (tile: StageTile) => `${tile.identity}:${tile.kind === 'screen' ? 'screen' : 'person'}`;

/** The focus key of the Spotlight rows: after one is dismissed, the next one, else the large tile. */
const OFFERS_KEY = 'offers';

/**
 * Keeps the keyboard's place (the desktop's `keep_focus`): when what had the focus is gone because its tile moved
 * or changed, the focus goes to that tile's button, or to its named group, where it now is. A mouse is left alone.
 */
function useKeptFocus() {
  const root = useRef<HTMLDivElement>(null);
  const held = useRef<{ key: string; element: Element } | null>(null);
  const keyboard = useRef(false);
  useLayoutEffect(() => {
    const lost = held.current;
    if (!keyboard.current || lost === null || lost.element.isConnected) return;
    if (document.activeElement !== null && document.activeElement !== document.body) return;
    const find = (selector: string) => root.current?.querySelector<HTMLElement>(selector);
    const place =
      lost.key === OFFERS_KEY ? find('[data-offers] button') : find(`[data-tile="${CSS.escape(lost.key)}"]`);
    const next = place ?? find('[data-testid="lounge-room-stage"]');
    const target = next?.matches('button') ? next : next?.querySelector<HTMLElement>('button, [role="group"]');
    if (!target) return;
    if (!target.matches('button')) target.tabIndex = -1;
    target.focus();
  });
  return {
    ref: root,
    onKeyDownCapture: () => {
      keyboard.current = true;
    },
    onPointerDownCapture: () => {
      keyboard.current = false;
    },
    onFocus: (event: FocusEvent<HTMLDivElement>) => {
      const element = event.target as Element;
      // Not what is portaled out of the screen (a menu, a popover).
      if (!root.current?.contains(element)) return;
      const key = element.closest('[data-tile]')?.getAttribute('data-tile') ?? (element.closest('[data-offers]') && OFFERS_KEY);
      held.current = key ? { key, element } : null;
    },
  };
}

/** The space between grid tiles. */
const GAP = 12;

/** Room around tiles for the speaking ring, which a scrolling box would clip. */
const RING = 4;

const FIT = { width: 'min(100cqw, calc(100cqh * 16 / 9))' } as const;

/** A tile beside or under the large one. */
const STRIP_TILE = 160;

/** The most shares Spotlight names over the stage before "and N more", and how wide those rows grow. */
const MAX_OFFERS = 2;
const OFFERS_MAX_WIDTH = 480;

const LAYOUT_BUTTONS: Record<CallLayout, { icon: IconName; label: string }> = {
  grid: { icon: 'LayoutGrid', label: 'Grid layout' },
  sidebar: { icon: 'PanelRight', label: 'Sidebar layout' },
  spotlight: { icon: 'Monitor', label: 'Spotlight layout' },
};

export function hereLine(count: number): string {
  return count === 0 ? "Nobody's here yet" : `${count} here`;
}

interface MenuTarget {
  identity: string;
  name: string;
  avatarFileId: string | null;
  deafened: boolean;
  /** The community the call was in as the menu was asked for. */
  communityId: string | null;
  /** The row button, or the tile (its wrapper) the right-click opened on: focus returns here. */
  anchor: HTMLElement | null;
  /** A right-click at the cursor; absent for a People row. */
  point?: { x: number; y: number };
}

/**
 * One stage tile and the element its menu is anchored to (the wrapper, so focus
 * returns to the tile the right-click opened on).
 */
function TileSlot({
  tile,
  stage,
  focused = false,
  style,
  testId,
  onOpenMenu,
  onClickPicture,
  ...tileProps
}: {
  tile: StageTile;
  stage: VoiceStage;
  focused?: boolean;
  style?: CSSProperties;
  testId?: string;
  /**
   * A click on the picture of a tile that is not a button itself: one with its own button, or a person with no
   * video (whose tile stays a named group with its marks). The keyboard's way is the layout buttons.
   */
  onClickPicture?: () => void;
  onPress?: () => void;
  pressLabel?: string;
  onWatched?: () => void;
  onStopped?: () => void;
  onOpenMenu(tile: StageTile, at: { x: number; y: number }, anchor: HTMLElement | null): void;
}): JSX.Element {
  const opener = useRef<HTMLDivElement>(null);
  return (
    // A mouse shortcut only: the keyboard leaves a layout with the layout buttons.
    // eslint-disable-next-line jsx-a11y/click-events-have-key-events, jsx-a11y/no-static-element-interactions
    <div
      ref={opener}
      data-tile={tileKey(tile)}
      style={style}
      data-testid={testId}
      onClick={
        onClickPicture &&
        ((event) => {
          const target = event.target as Element;
          // Not a button, and not something portaled out of the tile (a menu or popover).
          if (event.currentTarget.contains(target) && target.closest('button') === null) onClickPicture();
        })
      }
    >
      <RoomTile
        {...tileProps}
        tile={tile}
        stage={stage}
        focused={focused}
        onOpenActions={(at) =>
          onOpenMenu(tile, at, opener.current?.querySelector<HTMLElement>('button,[tabindex]') ?? opener.current)
        }
      />
    </div>
  );
}

export function RoomCall({
  name,
  stage,
  controls,
  layout,
  onLayoutChange,
  connection,
  communityId,
  variant = 'stage',
  headerActions,
  peopleOpen = false,
  callKey,
}: RoomCallProps): JSX.Element {
  const [open, setOpen] = useState(peopleOpen);
  const [menu, setMenu] = useState<MenuTarget | null>(null);
  const { tiles, people, setFocus } = stage;
  const count = people.count;
  const phone = useWidthRange() === 'phone';
  const [view, setView] = useState(() => (callKey ? readCallView(callKey)?.view : undefined) ?? startView(layout));
  const [dismissed, setDismissed] = useState<ReadonlySet<string>>(
    () => (callKey ? readCallView(callKey)?.dismissed : undefined) ?? new Set(),
  );
  useEffect(() => {
    if (callKey) saveCallView(callKey, { view, dismissed });
  }, [callKey, view, dismissed]);
  // A share that ended is forgotten: the next one by the same person is offered again.
  useEffect(() => {
    if (tiles.length === 0) return;
    setDismissed((current) => {
      const kept = [...current].filter((id) => tiles.some((tile) => tile.id === id));
      return kept.length === current.size ? current : new Set(kept);
    });
  }, [tiles]);
  const focusKeeper = useKeptFocus();
  // A phone has one arrangement (a watched share on stage over a strip, else the grid); elsewhere the chosen layout.
  // With nothing to choose between (alone, no share) it is the grid, which also shows who is not here.
  const arranged = phone || !offersLayouts(tiles, count) ? null : arrange(tiles, view);
  const large = arranged !== null && arranged.layout !== 'grid' ? arranged : null;
  const focus = phone ? stage.focus : (large?.main ?? null);
  const strip = phone ? stage.strip : large?.layout === 'sidebar' ? large.rest : [];
  const grid = phone ? stage.grid : large === null ? tiles : [];
  const offers =
    large?.layout === 'spotlight'
      ? large.rest.filter((tile) => tile.kind === 'screen' && tile.offered && !dismissed.has(tile.id))
      : [];
  // The menu belongs to someone still here: a person who leaves takes it with them.
  const menuOpen = menu !== null && people.people.some((person) => person.id === menu.identity);
  useEffect(() => {
    if (menu && !people.people.some((person) => person.id === menu.identity)) setMenu(null);
  }, [menu, people.people]);
  // A phone is tall and narrow: two columns, and the rows share the height. Elsewhere more columns as the room fills.
  const cols = grid.length <= 1 ? 1 : phone || grid.length <= 6 ? 2 : 3;
  const rows = Math.max(1, Math.ceil(grid.length / cols));

  const openRowMenu = (person: VoiceRoomPerson, anchor: HTMLElement) =>
    setMenu({
      identity: person.id,
      name: person.name,
      avatarFileId: person.avatarFileId,
      deafened: person.deafened,
      communityId,
      anchor,
    });
  const openTileMenu = (tile: StageTile, at: { x: number; y: number }, anchor: HTMLElement | null) =>
    setMenu({
      identity: tile.identity,
      name: tile.name,
      avatarFileId: tile.avatarFileId,
      deafened: tile.deafened,
      communityId,
      anchor,
      point: at,
    });

  const inline = variant === 'inline';

  /** What a tile does when clicked and watched, by where it is drawn. */
  const actionsFor = (tile: StageTile, place: 'grid' | 'main' | 'strip') => {
    if (phone) {
      // A watched video in the grid or the strip goes on stage; a share you Watch goes there by itself.
      const video = tile.kind === 'screen' || tile.kind === 'camera';
      return {
        onPress: place !== 'main' && video && !tile.isLocal ? () => setFocus(tile.id) : undefined,
        onWatched: tile.kind === 'screen' ? () => setFocus(tile.id) : undefined,
        onStopped: () => setFocus(null),
      };
    }
    const click =
      !canBeLarge(tile) || !offersLayouts(tiles, count)
        ? undefined
        : place === 'strip'
          ? () => setView((current) => togglePin(current, tile.id))
          : () => setView((current) => toggleSpotlight(current, tile.id, layout));
    const leaving = place === 'main' && view.mode === 'spotlight' && view.spotlit === tile.id;
    return {
      onPress: click,
      ...(leaving && { pressLabel: 'Leave spotlight' }),
      // Watched from the strip, it goes large. An offered camera is still the person's avatar tile: pin the
      // camera's own id, which is the tile once its picture arrives.
      onWatched:
        place === 'strip'
          ? () => setView((current) => pinTile(current, tile.kind === 'avatar' ? `${tile.identity}:camera` : tile.id))
          : undefined,
    };
  };
  const header = (
    <>
      {inline ? (
        // The conversation's header names the call: here only who is in it.
        <Stack fill gap="xs">
          <Text variant="meta" tone="secondary" truncate>
            {hereLine(count)}
          </Text>
        </Stack>
      ) : (
        <Stack fill gap="xs">
          <Text variant="title" as="h1" truncate>
            {name}
          </Text>
          <Text variant="meta" tone="secondary">
            {hereLine(count)}
          </Text>
        </Stack>
      )}
      {/* Inline, the call is only shown while you are in it: the pill would say nothing (and crowd a phone's row). */}
      {people.youAreHere && !inline && <Pill tone="accent">{"You're here"}</Pill>}
      {connection}
      {!phone && offersLayouts(tiles, count) && (
        <div role="group" aria-label="Layout" style={{ display: 'flex' }}>
          {CALL_LAYOUTS.map((mode) => (
            <IconButton
              key={mode}
              icon={LAYOUT_BUTTONS[mode].icon}
              label={LAYOUT_BUTTONS[mode].label}
              selected={view.mode === mode}
              onClick={() => {
                setView((current) => chooseLayout(current, mode));
                onLayoutChange(mode);
              }}
            />
          ))}
        </div>
      )}
      {inline && headerActions}
      <IconButton icon="Users" label={`Show people, ${count}`} onClick={() => setOpen(true)} />
    </>
  );

  /** A tile in the grid or the column: a video is a button, a person with no video takes a mouse click. */
  const pressProps = (tile: StageTile, place: 'grid' | 'strip') => {
    const actions = actionsFor(tile, place);
    return tile.kind === 'avatar' ? { ...actions, onPress: undefined, onClickPicture: actions.onPress } : actions;
  };

  const tileColumn = (list: StageTile[]) =>
    list.map((tile) => (
      <TileSlot
        key={tile.id}
        tile={tile}
        stage={stage}
        style={{ flex: `0 0 auto`, width: STRIP_TILE }}
        onOpenMenu={openTileMenu}
        {...pressProps(tile, 'strip')}
      />
    ));

  const mainTile = (tile: StageTile, style: CSSProperties, testId?: string) => {
    const actions = actionsFor(tile, 'main');
    // Someone else's watched video has Stop watching on it, so the tile itself cannot be the button.
    const plain = tile.kind === 'avatar' || (!tile.isLocal && tile.track !== null);
    return (
      <TileSlot
        tile={tile}
        stage={stage}
        focused
        style={style}
        testId={testId}
        onOpenMenu={openTileMenu}
        {...actions}
        onClickPicture={plain ? actions.onPress : undefined}
        onPress={plain ? undefined : actions.onPress}
      />
    );
  };

  const offerRows = offers.length > 0 && (
    <div
      data-offers
      style={{ position: 'absolute', top: GAP, left: GAP, right: GAP, display: 'flex', justifyContent: 'center' }}
    >
      <div style={{ width: '100%', maxWidth: OFFERS_MAX_WIDTH }}>
        <Card>
          {offers.slice(0, MAX_OFFERS).map((tile) => (
            <ListRow
              key={tile.id}
              primary={`${tile.name} is sharing their screen`}
              trailing={
                <Stack direction="row" gap="xs">
                  <Button
                    variant="soft"
                    size="sm"
                    aria-label={`Watch ${tile.name}'s screen`}
                    onClick={() => {
                      stage.watch({ identity: tile.identity, kind: 'screen' });
                      setView((current) => watchInSpotlight(current, tile.id));
                    }}
                  >
                    Watch
                  </Button>
                  <IconButton
                    icon="X"
                    size="sm"
                    label={`Dismiss ${tile.name}'s screen share`}
                    onClick={() => setDismissed((current) => new Set(current).add(tile.id))}
                  />
                </Stack>
              }
            />
          ))}
          {offers.length > MAX_OFFERS && (
            <ListRow
              primary={`and ${offers.length - MAX_OFFERS} more`}
              trailing={
                <Button
                  variant="ghost"
                  size="sm"
                  aria-label="Show every share in the grid"
                  // Not remembered: the next call starts on the layout last chosen.
                  onClick={() => setView((current) => chooseLayout(current, 'grid'))}
                >
                  Show all
                </Button>
              }
            />
          )}
        </Card>
      </div>
    </div>
  );

  const stageBody =
    large !== null ? (
      // The large tile takes what the column leaves; each side sizes its own tiles.
      <div style={{ display: 'flex', gap: GAP, width: '100cqw', height: '100cqh', position: 'relative' }}>
        <div
          data-testid="lounge-room-stage"
          style={{ flex: '1 1 0', minWidth: 0, display: 'flex', alignItems: 'center', justifyContent: 'center', containerType: 'size' }}
        >
          {mainTile(large.main, FIT)}
        </div>
        {strip.length > 0 && (
          <div
            data-testid="lounge-room-strip"
            style={{ flex: '0 0 auto', display: 'flex', flexDirection: 'column', justifyContent: 'safe center', gap: GAP, overflowY: 'auto', padding: RING }}
          >
            {tileColumn(strip)}
          </div>
        )}
        {offerRows}
      </div>
    ) : focus !== null ? (
      mainTile(focus, FIT, 'lounge-room-stage')
    ) : grid.length === 1 ? (
      <TileSlot
        tile={grid[0]}
        stage={stage}
        style={FIT}
        testId="lounge-room-stage"
        onOpenMenu={openTileMenu}
        {...pressProps(grid[0], 'grid')}
      />
    ) : (
      <div
        data-testid="lounge-room-stage"
        style={{
          display: 'grid',
          gridTemplateColumns: `repeat(${cols}, minmax(0, 1fr))`,
          gap: GAP,
          alignContent: 'safe center',
          // Wide enough for tiles as big as the stage's height allows, never wider than the stage.
          width: `min(100cqw, calc((100cqh - ${(rows - 1) * GAP + 2 * RING}px) * 16 / 9 * ${cols} / ${rows} + ${(cols - 1) * GAP + 2 * RING}px))`,
          // Room for the speaking ring, which the scrolling box would clip.
          padding: RING,
          boxSizing: 'border-box',
          maxHeight: '100%',
          overflowY: 'auto',
        }}
      >
        {grid.map((tile) => (
          <TileSlot
            key={tile.id}
            tile={tile}
            stage={stage}
            style={{ minWidth: 0 }}
            onOpenMenu={openTileMenu}
            {...pressProps(tile, 'grid')}
          />
        ))}
      </div>
    );

  return (
    <div {...focusKeeper} style={{ display: 'contents' }}>
      <StageLayout
        inIsland
        compact={inline}
        stageLabel={name}
        header={header}
        stage={stageBody}
        strip={
          phone && strip.length > 0 ? (
            // Centred while it fits; a long strip scrolls from its first tile (the strip's own centring would cut it).
            <div
              data-testid="lounge-room-strip"
              style={{ display: 'flex', gap: GAP, justifyContent: 'safe center', width: '100%', overflowX: 'auto', padding: RING }}
            >
              {tileColumn(strip)}
            </div>
          ) : undefined
        }
        controls={controls}
        side={<RoomPeople youId={people.localIdentity} people={people.people} speaking={people.speaking} onOpenMenu={openRowMenu} />}
        sideLabel="People"
        sideOpen={open}
        onSideClose={() => setOpen(false)}
      />
      {menuOpen && <CloseOnRouteChange onChange={() => setMenu(null)} />}
      {menuOpen && menu !== null && (
        <RoomUserMenu
          key={`${menu.identity}:${menu.point ? 'point' : 'anchor'}`}
          open
          identity={menu.identity}
          name={menu.name}
          avatarFileId={menu.avatarFileId}
          communityId={menu.communityId}
          deafened={menu.deafened}
          anchor={menu.anchor}
          point={menu.point}
          onClose={() => setMenu(null)}
        />
      )}
    </div>
  );
}
