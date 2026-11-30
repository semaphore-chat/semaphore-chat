import type { JSX } from 'react';
import { styled } from '@mui/material/styles';
import { tokens } from '../../theme/generated/tokens';
import { kitTheme } from '../theme/KitProvider';
import { railFill, useSurface, type Surface } from '../theme/onSurface';
import { transientProps } from '../theme/transientProps';

export interface LevelMeterProps {
  /** The accessible name: what the level measures ("Microphone level"). */
  label: string;
  /** The current level, 0 to 100 (clamped and rounded). */
  value: number;
  /** Where the level should not go: a marker across the track, 0 to 100. */
  threshold?: number;
}

/** The same track as LinearProgress: the rail of the layer, filled with the accent. */
const Track = styled('div', { shouldForwardProp: transientProps })<{ $on: Surface }>(({ theme, $on }) => {
  const { palette } = kitTheme(theme);
  return {
    position: 'relative',
    boxSizing: 'border-box',
    width: '100%',
    height: `${tokens.space.sm}px`,
    overflow: 'hidden',
    borderRadius: `${tokens.radius.full}px`,
    background: railFill(palette, $on),
  };
});

const Fill = styled('div')(({ theme }) => ({
  position: 'absolute',
  top: 0,
  bottom: 0,
  left: 0,
  height: '100%',
  borderRadius: `${tokens.radius.full}px`,
  background: kitTheme(theme).palette.accent,
}));

/** The threshold mark reads over both the rail and the fill, so it is the text role, not a tone. */
const Marker = styled('span')(({ theme }) => ({
  position: 'absolute',
  top: 0,
  bottom: 0,
  width: `${tokens.border.selected}px`,
  transform: 'translateX(-50%)',
  background: kitTheme(theme).palette.text,
}));

/**
 * A horizontal level meter: a fill to `value`, and a mark at `threshold` when one is
 * given. The meter is named by `label` and reports the level to assistive technology;
 * the fill and the marker are its picture.
 */
export function LevelMeter({ label, value, threshold }: LevelMeterProps): JSX.Element {
  const on = useSurface();
  const percent = Math.min(100, Math.max(0, Math.round(Number.isNaN(value) ? 0 : value)));
  const mark =
    threshold === undefined || !Number.isFinite(threshold) ? undefined : Math.min(100, Math.max(0, threshold));
  return (
    <Track $on={on} role="meter" aria-label={label} aria-valuemin={0} aria-valuemax={100} aria-valuenow={percent}>
      <Fill aria-hidden="true" data-kit-level-fill="" style={{ width: `${percent}%` }} />
      {mark !== undefined && (
        <Marker
          aria-hidden="true"
          data-kit-level-threshold=""
          style={{ left: `${mark}%` }}
        />
      )}
    </Track>
  );
}
