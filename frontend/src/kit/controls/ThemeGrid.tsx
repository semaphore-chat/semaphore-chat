import { useId, type JSX } from 'react';
import { styled } from '@mui/material/styles';
import type { Palette } from '../../theme/derive/derivePalette';
import { tokens } from '../../theme/generated/tokens';
import { Icon } from '../display/Icon';
import { visuallyHidden } from '../theme/a11y';
import { kitTheme } from '../theme/KitProvider';
import { focusRing } from '../theme/states';
import { transientProps } from '../theme/transientProps';

export interface ThemeOption {
  value: string;
  name: string;
  /** One line about the look, read out after the name. */
  line: string;
  highContrast?: boolean;
  /** The colors the tile is drawn in. */
  palette: Palette;
}

export interface ThemeGridProps {
  /** Names the radio group ("Dark themes"); say it in a heading too, it is not drawn. */
  label: string;
  /** The picked option, or null for none. */
  value: string | null;
  onChange: (value: string) => void;
  options: readonly ThemeOption[];
}

/** A tile is at least this wide where three fit beside each other; on a narrower screen there are still three. */
const MIN_TILE = 132;
const GAP = tokens.space.md;

const Grid = styled('div')({
  display: 'grid',
  gridTemplateColumns: `repeat(auto-fill, minmax(min(${MIN_TILE}px, calc((100% - ${2 * GAP}px) / 3)), 1fr))`,
  gap: `${GAP}px`,
  minWidth: 0,
  // Room for the picked tile's ring, which is drawn outside it.
  padding: `${2 * tokens.border.selected}px`,
});

const Tile = styled('label')({
  position: 'relative',
  display: 'flex',
  flexDirection: 'column',
  gap: `${tokens.space.sm}px`,
  minWidth: 0,
  cursor: 'pointer',
});

/** The real radio covers the whole tile: invisible, but focusable and clickable. */
const Input = styled('input')({
  position: 'absolute',
  inset: 0,
  width: '100%',
  height: '100%',
  margin: 0,
  opacity: 0,
  cursor: 'inherit',
});

const Art = styled('span', { shouldForwardProp: transientProps })<{ $on: boolean }>(({ theme, $on }) => {
  const { palette } = kitTheme(theme);
  return {
    position: 'relative',
    display: 'block',
    borderRadius: `${tokens.radius.card}px`,
    pointerEvents: 'none',
    // Picked: a ring of the text color with a gap of the surface, and a check. Never color alone.
    boxShadow: $on
      ? `0 0 0 ${tokens.border.selected}px ${palette.surface}, 0 0 0 ${2 * tokens.border.selected}px ${palette.text}`
      : `0 0 0 ${tokens.border.hairline}px ${palette.hairline}`,
    'input:focus-visible ~ &': focusRing(palette, 2 * tokens.border.selected + tokens.border.focusOffset),
  };
});

const Check = styled('span')(({ theme }) => {
  const { palette } = kitTheme(theme);
  return {
    position: 'absolute',
    top: `${tokens.space.xs}px`,
    right: `${tokens.space.xs}px`,
    display: 'flex',
    padding: `${tokens.space['2xs']}px`,
    borderRadius: `${tokens.radius.full}px`,
    background: palette.text,
    color: palette.surface,
  };
});

const Name = styled('span', { shouldForwardProp: transientProps })<{ $on: boolean }>(({ theme, $on }) => ({
  color: kitTheme(theme).palette.text,
  fontFamily: theme.typography.fontFamily,
  fontSize: `${tokens.text.meta.size}px`,
  lineHeight: `${tokens.text.meta.line}px`,
  fontWeight: $on ? tokens.text.name.weight : undefined,
  textAlign: 'center',
  overflowWrap: 'anywhere',
  pointerEvents: 'none',
}));

/** A bar of the drawing: a line of text, a list row, the composer. */
function bar(color: string, width: string, height: number = tokens.space.xs) {
  return (
    <span
      style={{ display: 'block', flexShrink: 0, width, height, borderRadius: tokens.radius.full, background: color }}
    />
  );
}

/** The app in miniature: the frame, two islands, the picked item, lines of text and the composer. Plain boxes. */
function Drawing({ palette }: { palette: Palette }): JSX.Element {
  const island = {
    display: 'flex',
    flexDirection: 'column',
    gap: tokens.space.xs,
    minWidth: 0,
    boxSizing: 'border-box',
    padding: tokens.space.xs,
    borderRadius: tokens.radius.sm,
    background: palette.surface,
    border: `${tokens.border.hairline}px solid ${palette.edge}`,
  } as const;
  return (
    <span
      data-theme-drawing
      style={{
        display: 'flex',
        gap: tokens.space.xs,
        aspectRatio: '4 / 3',
        boxSizing: 'border-box',
        padding: tokens.space.xs,
        overflow: 'hidden',
        borderRadius: 'inherit',
        background: `linear-gradient(180deg, ${palette.frame}, ${palette.frameEnd})`,
      }}
    >
      <span style={{ ...island, flex: '0 0 30%' }}>
        {bar(palette.accent, '100%', tokens.space.sm)}
        {bar(palette.textDim, '80%')}
        {bar(palette.textDim, '60%')}
      </span>
      <span style={{ ...island, flex: '1 1 0' }}>
        {bar(palette.text, '50%')}
        {bar(palette.textSecondary, '90%')}
        {bar(palette.textSecondary, '70%')}
        <span style={{ flex: '1 1 0' }} />
        {bar(palette.fill, '100%', tokens.space.md)}
      </span>
    </span>
  );
}

/**
 * Looks to pick one of: a grid of drawn tiles with their names, as native radios (arrows move and pick). Three across on
 * a phone, more where there is room.
 */
export function ThemeGrid({ label, value, onChange, options }: ThemeGridProps): JSX.Element {
  const uid = useId();
  return (
    <Grid role="radiogroup" aria-label={label}>
      {options.map((option) => {
        const on = option.value === value;
        const nameId = `${uid}-${option.value}-name`;
        const lineId = `${uid}-${option.value}-line`;
        return (
          <Tile key={option.value} title={option.line}>
            <Input
              type="radio"
              name={uid}
              value={option.value}
              checked={on}
              aria-labelledby={nameId}
              aria-describedby={lineId}
              onChange={() => onChange(option.value)}
            />
            <Art aria-hidden="true" $on={on}>
              <Drawing palette={option.palette} />
              {on && (
                <Check data-theme-check>
                  <Icon name="Check" size="sm" tone="inherit" />
                </Check>
              )}
            </Art>
            <Name id={nameId} $on={on}>
              {option.name}
            </Name>
            <span id={lineId} style={visuallyHidden}>
              {option.highContrast ? `${option.line} High contrast.` : option.line}
            </span>
          </Tile>
        );
      })}
    </Grid>
  );
}
