/**
 * The voice room while you are in it (or joining): the header (name, who is here, "You're here", the People
 * button), the stage (the focused tile, or a grid when nothing is focused), the strip (the rest), the People Sheet and
 * the controls. Presentational: the stage comes from `useVoiceStage` and the controls are a slot, so stories feed fakes.
 *
 * Sizing: one tile alone, and the focused tile, take the biggest 16:9 box the stage holds (the stage is a size
 * container); several tiles share a grid that scrolls inside the stage rather than cutting tiles off. Strip tiles
 * are a fixed 160 px, scrolling sideways.
 */
import { useState, type JSX, type ReactNode } from 'react';
import { IconButton, Pill, Stack, StageLayout, Text, useWidthRange } from '../../../../kit';
import type { VoiceStage } from '../../../../data/voiceStage';
import { RoomPeople } from './RoomPeople';
import { RoomTile } from './RoomTile';

export interface RoomCallProps {
  name: string;
  stage: VoiceStage;
  /** The room's controls (`RoomControls`). */
  controls: ReactNode;
  /** The header's connection control (`RoomConnection`); absent in stories that do not show it. */
  connection?: ReactNode;
  /** Start with the People Sheet open (stories). */
  peopleOpen?: boolean;
}

/** The biggest 16:9 box the stage (a size container) holds. */
/** The space between grid tiles. */
const GAP = 12;

/** Room around tiles for the speaking ring, which a scrolling box would clip. */
const RING = 4;

const FIT = { width: 'min(100cqw, calc(100cqh * 16 / 9))' } as const;

export function hereLine(count: number): string {
  return count === 0 ? "Nobody's here yet" : `${count} here`;
}

export function RoomCall({ name, stage, controls, connection, peopleOpen = false }: RoomCallProps): JSX.Element {
  const [open, setOpen] = useState(peopleOpen);
  const { focus, strip, grid, people } = stage;
  const count = people.count;
  const phone = useWidthRange() === 'phone';
  // A phone is tall and narrow: two columns, and the rows share the height. Elsewhere more columns as the room fills.
  const cols = grid.length <= 1 ? 1 : phone || grid.length <= 6 ? 2 : 3;
  const rows = Math.max(1, Math.ceil(grid.length / cols));

  const header = (
    <>
      <Stack fill gap="xs">
        <Text variant="title" as="h1" truncate>
          {name}
        </Text>
        <Text variant="meta" tone="secondary">
          {hereLine(count)}
        </Text>
      </Stack>
      {people.youAreHere && <Pill tone="accent">{"You're here"}</Pill>}
      {connection}
      <IconButton icon="Users" label={`Show people, ${count}`} onClick={() => setOpen(true)} />
    </>
  );

  const stageBody =
    focus !== null ? (
      <div data-testid="lounge-room-stage" style={FIT}>
        <RoomTile tile={focus} stage={stage} focused />
      </div>
    ) : grid.length === 1 ? (
      <div data-testid="lounge-room-stage" style={FIT}>
        <RoomTile tile={grid[0]} stage={stage} />
      </div>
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
          <RoomTile key={tile.id} tile={tile} stage={stage} />
        ))}
      </div>
    );

  return (
    <StageLayout
      inIsland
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
              <div key={tile.id} style={{ flex: '0 0 160px', width: 160 }}>
                <RoomTile tile={tile} stage={stage} />
              </div>
            ))}
          </div>
        ) : undefined
      }
      controls={controls}
      side={<RoomPeople people={people.people} speaking={people.speaking} />}
      sideLabel="People"
      sideOpen={open}
      onSideClose={() => setOpen(false)}
    />
  );
}
