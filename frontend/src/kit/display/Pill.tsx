import type { JSX } from 'react';
import { styled } from '@mui/material/styles';
import { tokens } from '../../theme/generated/tokens';
import { kitTheme } from '../theme/KitProvider';
import { standOutFill, useSurface, type Surface } from '../theme/onSurface';
import { transientProps } from '../theme/transientProps';
import type { IconName } from '../icons/generated';
import { dotStyle } from './dot';
import { Icon } from './Icon';

export type PillTone = 'neutral' | 'accent' | 'danger' | 'positive' | 'warning';
export type PillSize = 'sm' | 'md';

export interface PillProps {
  children: string;
  tone?: PillTone;
  /** A leading dot in the tone colour. */
  dot?: boolean;
  /** A leading dot in this colour (a role's, from `useRoleColour`) instead of the tone's. */
  dotColour?: string;
  icon?: IconName;
  size?: PillSize;
}

interface RootProps {
  $tone: PillTone;
  $size: PillSize;
  $on: Surface;
}

const Root = styled('span', { shouldForwardProp: transientProps })<RootProps>(
  ({ theme, $tone, $size, $on }) => {
    const { palette } = kitTheme(theme);
    const type = $size === 'sm' ? tokens.text.tag : { ...tokens.text.small, weight: tokens.text.bodyStrong.weight };
    const height = $size === 'sm' ? tokens.icon.lg : tokens.icon.xl;
    // The neutral fill stands out from whatever the pill sits on. The status tones keep a plain
    // chip on the accent pill, where the faint tint would not carry their colour.
    const fill = standOutFill(palette, $on);
    const chip = $on === 'accent' ? palette.fill : fill;
    const looks: Record<PillTone, { background: string; color: string }> = {
      neutral: { background: fill, color: palette.textSecondary },
      accent: { background: palette.accent, color: palette.onAccent },
      danger: { background: chip, color: palette.danger },
      positive: { background: chip, color: palette.positive },
      warning: { background: chip, color: palette.warning },
    };
    // On the accent pill: an accent pill inverts (on-accent fill, accent text) and a neutral one is a
    // faint on-accent tint with on-accent text. Status tones keep their colour.
    const onAccent: Partial<Record<PillTone, { background: string; color: string }>> = {
      accent: { background: palette.onAccent, color: palette.accent },
      neutral: { background: fill, color: palette.onAccent },
    };
    const look = ($on === 'accent' ? onAccent[$tone] : undefined) ?? looks[$tone];
    return {
      display: 'inline-flex',
      alignItems: 'center',
      flexShrink: 0,
      maxWidth: '100%',
      gap: `${tokens.space.xs}px`,
      boxSizing: 'border-box',
      height: `${height}px`,
      padding: `0 ${tokens.space.sm}px`,
      borderRadius: `${tokens.radius.full}px`,
      fontFamily: theme.typography.fontFamily,
      fontSize: `${type.size}px`,
      lineHeight: `${type.line}px`,
      fontWeight: type.weight,
      whiteSpace: 'nowrap',
      ...look,
    };
  },
);

// The same colour as the text, so the dot always matches its tone.
const Dot = styled('span')(dotStyle('currentColor'));

/** The label gives way (an ellipsis) before the pill outgrows its row. */
const Label = styled('span')({
  minWidth: 0,
  overflow: 'hidden',
  textOverflow: 'ellipsis',
});

/**
 * A small rounded tag: a role, a status, or the selected item. Always text;
 * the tone colours it, and `dot` or `icon` add a leading mark (decorative:
 * the text carries the meaning).
 */
export function Pill({ children, tone = 'neutral', dot = false, dotColour, icon, size = 'md' }: PillProps): JSX.Element {
  const on = useSurface();
  return (
    <Root $tone={tone} $size={size} $on={on}>
      {(dot || dotColour !== undefined) && <Dot aria-hidden="true" style={dotColour ? { color: dotColour } : undefined} />}
      {icon !== undefined && <Icon name={icon} size={size === 'sm' ? 'xs' : 'sm'} />}
      <Label>{children}</Label>
    </Root>
  );
}
