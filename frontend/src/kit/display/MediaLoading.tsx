import type { JSX } from 'react';
import { alpha, styled } from '@mui/material/styles';
import { tokens } from '../../theme/generated/tokens';
import { kitTheme } from '../theme/KitProvider';
import { transientProps } from '../theme/transientProps';
import { Ring } from './Spinner';

export interface MediaLoadingProps {
  /** What is loading. Also the accessible name. */
  words: string;
  /** For a box too small for the words: the spinner alone on its backing. */
  compact?: boolean;
  /** Not a `status` of its own: what is around it says the wait. */
  silent?: boolean;
  /** The box has the browser's control bar along its bottom: it stays uncovered. */
  clearOfControls?: boolean;
}

/** The browser's video controls: the row of buttons and the timeline under it. */
export const CONTROLS_HEIGHT = tokens.control.lg + tokens.control.sm;

const Over = styled('div', { shouldForwardProp: transientProps })<{ $clear: boolean }>(({ theme, $clear }) => ({
  position: 'absolute',
  top: 0,
  insetInline: 0,
  // At most half of a very low box.
  bottom: $clear ? `min(${CONTROLS_HEIGHT}px, 50%)` : 0,
  display: 'flex',
  alignItems: 'center',
  justifyContent: 'center',
  padding: `${tokens.space.xs}px`,
  borderRadius: 'inherit',
  background: kitTheme(theme).palette.scrim,
  pointerEvents: 'none',
}));

const Backing = styled('div', { shouldForwardProp: transientProps })<{ $compact: boolean; $tight: boolean }>(({ theme, $compact, $tight }) => ({
  display: 'flex',
  flexDirection: 'column',
  alignItems: 'center',
  gap: `${$tight ? tokens.space.xs : tokens.space.sm}px`,
  maxWidth: '100%',
  boxSizing: 'border-box',
  // Less above the controls, so the words fit a 16:9 message video.
  padding: `${$compact || $tight ? tokens.space.sm : tokens.space.md}px`,
  borderRadius: `${tokens.radius.md}px`,
  // The scrim's own dark, near solid: white reads on it over any picture.
  background: alpha(kitTheme(theme).palette.scrim, 0.9),
  color: theme.palette.common.white,
  fontFamily: theme.typography.fontFamily,
  fontSize: `${tokens.text.body.size}px`,
  lineHeight: `${tokens.text.body.line}px`,
  textAlign: 'center',
  // The ring keeps its size in a low box.
  '& > *': { flexShrink: 0 },
}));

/**
 * The wait for a picture, over the whole of its box (the parent is positioned): the picture dimmed, and in the
 * middle a large spinner and words on a dark backing. A polite `status` named by its words. It takes no clicks.
 */
export function MediaLoading({ words, compact = false, silent = false, clearOfControls = false }: MediaLoadingProps): JSX.Element {
  const accessibility = silent
    ? ({ 'aria-hidden': true } as const)
    : ({ role: 'status', 'aria-live': 'polite', 'aria-label': words } as const);
  return (
    <Over {...accessibility} $clear={clearOfControls}>
      <Backing $compact={compact} $tight={clearOfControls}>
        <Ring side={compact ? tokens.control.sm : tokens.control.md} />
        {!compact && <span>{words}</span>}
      </Backing>
    </Over>
  );
}
