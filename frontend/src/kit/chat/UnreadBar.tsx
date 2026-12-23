import type { JSX } from 'react';
import { styled } from '@mui/material/styles';
import { tokens } from '../../theme/generated/tokens';
import { Button } from '../controls/Button';
import { reducedMotion } from '../overlays/surface';
import { kitTheme } from '../theme/KitProvider';
import { mix } from '../theme/mix';
import { SurfaceContext } from '../theme/onSurface';
import { shadow } from '../theme/shadow';

export interface UnreadBarProps {
  /** How many are new, and since when ("12 new messages since 3:42 PM"). */
  label: string;
  /** Go to the first unread message. */
  onJump: () => void;
  /** Mark the conversation read to its newest message. */
  onMarkRead: () => void;
}

const JUMP_HINT = 'Jump to the first unread message';

const Root = styled('div')(({ theme }) => {
  const lounge = kitTheme(theme);
  const { palette } = lounge;
  return {
    // Across the top of the list it belongs to (its positioned container), over the rows.
    position: 'absolute',
    top: `${tokens.space.xs}px`,
    insetInline: `${tokens.space.sm}px`,
    zIndex: 1,
    display: 'flex',
    alignItems: 'center',
    gap: `${tokens.space.sm}px`,
    boxSizing: 'border-box',
    minHeight: `${tokens.control.md}px`,
    paddingRight: `${tokens.space.xs}px`,
    overflow: 'hidden',
    borderRadius: `${tokens.radius.md}px`,
    background: palette.accent,
    color: palette.onAccent,
    boxShadow: shadow(lounge, 'island'),
  };
});

const Jump = styled('button')(({ theme }) => {
  const { palette } = kitTheme(theme);
  const type = tokens.text.small;
  return {
    ...reducedMotion,
    flex: '1 1 auto',
    minWidth: 0,
    alignSelf: 'stretch',
    margin: 0,
    border: 'none',
    padding: `0 0 0 ${tokens.space.md}px`,
    background: palette.accent,
    color: 'inherit',
    textAlign: 'start',
    fontFamily: theme.typography.fontFamily,
    fontSize: `${type.size}px`,
    lineHeight: `${type.line}px`,
    fontWeight: tokens.text.bodyStrong.weight,
    cursor: 'pointer',
    transition: `background-color ${tokens.motion.fast}ms`,
    // Inside the bar, in the ink that reads on the accent.
    '&:focus-visible': { outline: `2px solid ${palette.onAccent}`, outlineOffset: '-4px' },
    '@media (hover: hover)': {
      '&:hover': { background: mix(palette.text, palette.accent, tokens.state.hoverOnFill) },
    },
    '&:active': { background: mix(palette.text, palette.accent, tokens.state.pressedOnFill) },
  };
});

const Label = styled('span')({ display: 'block', overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' });

/**
 * The bar across the top of a message list while the first unread message is above the view: one line on the accent
 * that goes to it, and "Mark as read". It places itself a small gap below the top edge of its positioned container
 * (the list region). A label too long for the line is cut with an ellipsis; its whole text is the button's name.
 */
export function UnreadBar({ label, onJump, onMarkRead }: UnreadBarProps): JSX.Element {
  return (
    <Root role="region" aria-label="Unread messages">
      <Jump type="button" onClick={onJump} title={label} aria-label={label} aria-description={JUMP_HINT}>
        <Label aria-hidden="true">{label}</Label>
      </Jump>
      <SurfaceContext value="accent">
        <Button size="sm" onClick={onMarkRead}>
          Mark as read
        </Button>
      </SurfaceContext>
    </Root>
  );
}
