import type { JSX } from 'react';
import { styled } from '@mui/material/styles';
import { tokens } from '../../theme/generated/tokens';
import type { Palette } from '../../theme/derive/derivePalette';
import { kitTheme } from '../theme/KitProvider';
import { railFill, useSurface, type Surface } from '../theme/onSurface';
import { readableBackground } from '../theme/readable';
import { transientProps } from '../theme/transientProps';

/** How many of the three bars are lit. */
export type SignalBarCount = 0 | 1 | 2 | 3;

/** What the lit bars mean: good, take care, bad, or not known. */
export type SignalTone = 'positive' | 'warning' | 'negative' | 'unknown';

export interface SignalBarsProps {
  /** How many bars are lit, 0 to 3. */
  bars: SignalBarCount;
  /** The colour of the lit bars, and what they mean. */
  tone: SignalTone;
  /** The accessible name: what the bars measure ("Connection", "Microphone"). */
  label: string;
}

/** 6, 10 and 14 px, built from the spacing scale. */
const HEIGHTS = [
  tokens.space.xs + tokens.space['2xs'],
  tokens.space.sm + tokens.space['2xs'],
  tokens.space.md + tokens.space['2xs'],
] as const;

const TONES: Record<SignalTone, (palette: Palette) => string> = {
  positive: (palette) => palette.positive,
  warning: (palette) => palette.warning,
  negative: (palette) => palette.danger,
  unknown: (palette) => palette.textSecondary,
};

/**
 * The tone colour as the palette derives it (4.5:1 on the surface); readableBackground
 * keeps a mark readable if a palette ever comes out weaker.
 */
function litFill(palette: Palette, tone: SignalTone): string {
  const colour = TONES[tone](palette);
  return readableBackground(colour, [palette.surface, palette.text])?.background ?? colour;
}

const Root = styled('span')({
  display: 'inline-flex',
  alignItems: 'flex-end',
  gap: `${tokens.space['2xs']}px`,
  flexShrink: 0,
});

const Bar = styled('span', { shouldForwardProp: transientProps })<{
  $height: number;
  $lit: boolean;
  $tone: SignalTone;
  $on: Surface;
}>(({ theme, $height, $lit, $tone, $on }) => {
  const { palette } = kitTheme(theme);
  return {
    display: 'block',
    width: `${tokens.space.xs}px`,
    height: `${$height}px`,
    borderRadius: `${tokens.radius.full}px`,
    // An unlit bar is the rail of the layer (as the LevelMeter's track): a ghost, so a lit bar of any tone, the
    // neutral one included, stands clear of it.
    background: $lit ? litFill(palette, $tone) : railFill(palette, $on),
  };
});

/** Three ascending bars, the first `bars` of them lit in the tone colour; the meaning is in the name. */
export function SignalBars({ bars, tone, label }: SignalBarsProps): JSX.Element {
  const on = useSurface();
  return (
    <Root role="img" aria-label={label}>
      {HEIGHTS.map((height, index) => (
        <Bar
          key={height}
          data-kit-signal-bar=""
          $height={height}
          $lit={index < bars}
          $tone={tone}
          $on={on}
        />
      ))}
    </Root>
  );
}
