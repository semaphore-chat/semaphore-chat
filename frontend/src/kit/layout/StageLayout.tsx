import { useRef, type JSX, type ReactNode } from 'react';
import { styled } from '@mui/material/styles';
import { tokens } from '../../theme/generated/tokens';
import { Island } from '../surfaces/Island';
import { Sheet } from '../overlays/Sheet';
import { useToastClearance } from '../behaviour/hosts/toasts';
import { transientProps } from '../theme/transientProps';
import { isPresent } from './present';

export interface StageLayoutProps {
  /** The title row: room name, who is here, how long. */
  header: ReactNode;
  /** The big thing: a shared screen or the people's tiles. */
  stage: ReactNode;
  /** A row of small tiles under the stage. Leaves no gap when left out. */
  strip?: ReactNode;
  /** The call controls, centred at the bottom. */
  controls: ReactNode;
  /** Names the main landmark. */
  stageLabel: string;
  /** The people. A Sheet at every width, shown while `sideOpen`. */
  side?: ReactNode;
  /** Names the Sheet. Falls back to "People". */
  sideLabel?: string;
  sideOpen?: boolean;
  onSideClose?: () => void;
  /**
   * Already inside a template's island (the centre of ThreeIslands: at compact and wide a room keeps the community
   * beside it; on a phone that island fills the frame): no island or landmark of its own, the header, stage, strip
   * and controls fill the island it is in. `stageLabel` is then unused; the island names the main.
   */
  inIsland?: boolean;
  /**
   * A call inside a conversation (a DM call over its chat): the header, stage side padding and controls take the
   * tighter `md` space and the header is only as tall as its row, so the stage keeps the room.
   */
  compact?: boolean;
}

/** Takes what the frame has left under a banner, so the island never outgrows it. */
const Fill = styled('div')({
  flex: '1 1 0',
  minWidth: 0,
  minHeight: 0,
  display: 'flex',
  flexDirection: 'column',
});

const Column = styled('div')({
  flex: '1 1 auto',
  minHeight: 0,
  display: 'flex',
  flexDirection: 'column',
});

const Header = styled('div', { shouldForwardProp: transientProps })<{ $compact: boolean }>(({ $compact }) => ({
  flex: '0 0 auto',
  display: 'flex',
  alignItems: 'center',
  gap: `${tokens.space.md}px`,
  minHeight: `${tokens.control.md + 2 * ($compact ? tokens.space.sm : tokens.space.lg)}px`,
  boxSizing: 'border-box',
  padding: `0 ${$compact ? tokens.space.md : tokens.space.lg}px`,
}));

/**
 * Takes the rest of the height. Whatever the stage holds is centred and held inside it: never cropped, never wider.
 * It is a size container, so its content can size itself to the room with `cqw` and `cqh` (a 16:9 picture that
 * fits whichever of the width or the height runs out first).
 */
/** The least height at which a compact stage still shows its tiles. */
const COMPACT_STAGE_MIN = 64;

const Stage = styled('div', { shouldForwardProp: transientProps })<{ $compact: boolean }>(({ $compact }) => ({
  flex: '1 1 0',
  minWidth: 0,
  minHeight: 0,
  boxSizing: 'border-box',
  display: 'flex',
  alignItems: 'center',
  justifyContent: 'center',
  overflow: 'hidden',
  containerType: 'size',
  // Compact: room above and below for a tile's speaking ring, which the stage's clipping would cut.
  padding: $compact ? `${tokens.space.xs}px ${tokens.space.md}px` : `0 ${tokens.space.lg}px`,
  '& > *': { maxWidth: '100%', maxHeight: '100%', minWidth: 0 },
  // A stage squeezed below a tile's smallest readable size shows nothing rather than slivers.
  ...($compact && { [`@container (max-height: ${COMPACT_STAGE_MIN}px)`]: { '& > *': { visibility: 'hidden' } } }),
}));

const Strip = styled('div', { shouldForwardProp: transientProps })<{ $compact: boolean }>(({ $compact }) => ({
  flex: '0 0 auto',
  display: 'flex',
  justifyContent: 'center',
  gap: `${tokens.space.md}px`,
  padding: `${tokens.space.md}px ${$compact ? tokens.space.md : tokens.space.lg}px 0`,
  overflowX: 'auto',
  overscrollBehaviorX: 'contain',
}));

const Controls = styled('div', { shouldForwardProp: transientProps })<{ $compact: boolean }>(({ $compact }) => ({
  flex: '0 0 auto',
  display: 'flex',
  flexWrap: 'wrap',
  alignItems: 'center',
  justifyContent: 'center',
  gap: `${tokens.space.md}px`,
  padding: $compact ? `${tokens.space.sm}px ${tokens.space.md}px` : `${tokens.space.lg}px`,
}));

const noop = () => undefined;

/**
 * The call screen: one island filling the frame (the `main`), a header row, the stage taking the rest of
 * the height with its content centred and contained, an optional strip, and the controls centred at the bottom.
 * Optional slots count as absent when `undefined`, `null`, `false` or `''`.
 * `side` (the people) is a Sheet at every width, shown while `sideOpen`. Render inside an `AppFrame`,
 * which keeps the controls above the home indicator. With `inIsland` it renders only the column, for a template's
 * island that already is the main (the Lounge's stage template).
 */
export function StageLayout({
  header,
  stage,
  strip,
  controls,
  stageLabel,
  side,
  sideLabel,
  sideOpen = false,
  onSideClose,
  inIsland = false,
  compact = false,
}: StageLayoutProps): JSX.Element {
  const controlsRef = useRef<HTMLDivElement>(null);
  useToastClearance(controlsRef);
  const column = (
    <Column>
      <Header data-slot="header" $compact={compact}>{header}</Header>
      <Stage data-slot="stage" $compact={compact}>{stage}</Stage>
      {isPresent(strip) && <Strip data-slot="strip" $compact={compact}>{strip}</Strip>}
      <Controls ref={controlsRef} data-slot="controls" $compact={compact}>
        {controls}
      </Controls>
    </Column>
  );
  return (
    <>
      {inIsland ? (
        column
      ) : (
        <Fill data-kit-toast-anchor="">
          <Island as="main" label={stageLabel} padding="none" scroll>
            {column}
          </Island>
        </Fill>
      )}
      {isPresent(side) && (
        <Sheet open={sideOpen} onClose={onSideClose ?? noop} title={sideLabel ?? 'People'}>
          {side}
        </Sheet>
      )}
    </>
  );
}
