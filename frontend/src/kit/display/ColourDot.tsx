import type { JSX } from 'react';
import { useTheme } from '@mui/material/styles';
import { tokens } from '../../theme/generated/tokens';
import { roleColour } from '../../theme/derive/roleColour';
import { kitTheme } from '../theme/KitProvider';
import { dotStyle } from './dot';

export interface ColourDotProps {
  /** A chosen colour, `#rrggbb`; adjusted to the theme as a role colour. Anything else draws in the text colour. */
  colour?: string | null;
  /** A status instead of a chosen colour: the small green dot beside "Recording". */
  tone?: 'positive';
}

/** The mark of a role's colour, in an icon's place. Decorative: the name beside it carries the meaning. */
export function ColourDot({ colour, tone }: ColourDotProps): JSX.Element {
  const theme = useTheme();
  const { palette } = kitTheme(theme);
  const drawn = tone ? palette[tone] : (roleColour(colour, palette, theme.palette.mode) ?? palette.text);
  return (
    <span
      aria-hidden="true"
      data-colour-dot={drawn}
      style={{ display: 'flex', alignItems: 'center', justifyContent: 'center', width: tokens.icon.md, height: tokens.icon.md, flexShrink: 0 }}
    >
      <span style={dotStyle(drawn)} />
    </span>
  );
}
