/**
 * The voice room while you are in it (or joining): the header (name, who is here, "You're here", the People
 * button), the stage (the focused tile, or a grid when nothing is focused), the strip (the rest), the People Sheet and
 * the controls. Presentational: the stage comes from `useVoiceStage` and the controls are a slot, so stories feed fakes.
 *
 * Every person has a menu: a People row's "More options" button opens it anchored there (the visible keyboard path),
 * a right-click on their tile opens it at the cursor with the tile as its opener, and the focused share's Volume
 * button is its own small popover.
 *
 * Sizing: one tile alone, and the focused tile, take the biggest 16:9 box the stage holds (the stage is a size
 * container); several tiles share a grid that scrolls inside the stage rather than cutting tiles off. Strip tiles
 * are a fixed 160 px, scrolling sideways.
 */
import { useEffect, useRef, useState, type CSSProperties, type JSX, type ReactNode } from 'react';
import { IconButton, Pill, Stack, StageLayout, Text, useWidthRange } from '../../../../kit';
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
}

/** The space between grid tiles. */
const GAP = 12;

/** Room around tiles for the speaking ring, which a scrolling box would clip. */
const RING = 4;

const FIT = { width: 'min(100cqw, calc(100cqh * 16 / 9))' } as const;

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
}: {
  tile: StageTile;
  stage: VoiceStage;
  focused?: boolean;
  style?: CSSProperties;
  testId?: string;
  onOpenMenu(tile: StageTile, at: { x: number; y: number }, anchor: HTMLElement | null): void;
}): JSX.Element {
  const opener = useRef<HTMLDivElement>(null);
  return (
    <div ref={opener} style={style} data-testid={testId}>
      <RoomTile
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
  connection,
  communityId,
  variant = 'stage',
  headerActions,
  peopleOpen = false,
}: RoomCallProps): JSX.Element {
  const [open, setOpen] = useState(peopleOpen);
  const [menu, setMenu] = useState<MenuTarget | null>(null);
  const { focus, strip, grid, people } = stage;
  const count = people.count;
  const phone = useWidthRange() === 'phone';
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
      {inline && headerActions}
      <IconButton icon="Users" label={`Show people, ${count}`} onClick={() => setOpen(true)} />
    </>
  );

  const stageBody =
    focus !== null ? (
      <TileSlot
        tile={focus}
        stage={stage}
        focused
        style={FIT}
        testId="lounge-room-stage"
        onOpenMenu={openTileMenu}
      />
    ) : grid.length === 1 ? (
      <TileSlot tile={grid[0]} stage={stage} style={FIT} testId="lounge-room-stage" onOpenMenu={openTileMenu} />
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
          <TileSlot key={tile.id} tile={tile} stage={stage} style={{ minWidth: 0 }} onOpenMenu={openTileMenu} />
        ))}
      </div>
    );

  return (
    <>
      <StageLayout
        inIsland
        compact={inline}
        stageLabel={name}
        header={header}
        stage={stageBody}
        strip={
          strip.length > 0 ? (
            // Centred while it fits; a long strip scrolls from its first tile (the strip's own centring would cut it).
            <div
              data-testid="lounge-room-strip"
              style={{ display: 'flex', gap: GAP, justifyContent: 'safe center', width: '100%', overflowX: 'auto', padding: RING }}
            >
              {strip.map((tile) => (
                <TileSlot
                  key={tile.id}
                  tile={tile}
                  stage={stage}
                  style={{ flex: '0 0 160px', width: 160 }}
                  onOpenMenu={openTileMenu}
                />
              ))}
            </div>
          ) : undefined
        }
        controls={controls}
        side={<RoomPeople people={people.people} speaking={people.speaking} onOpenMenu={openRowMenu} />}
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
    </>
  );
}
