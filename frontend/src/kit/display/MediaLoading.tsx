import { useEffect, useRef, useState, type JSX } from 'react';
import { alpha, styled } from '@mui/material/styles';
import { tokens } from '../../theme/generated/tokens';
import { kitTheme } from '../theme/KitProvider';
import { visuallyHidden } from '../theme/a11y';
import { transientProps } from '../theme/transientProps';
import { Ring } from './Spinner';

export interface MediaLoadingProps {
  /** What is loading. */
  words: string;
  /** For a box too small for the words: the spinner alone on its backing. */
  compact?: boolean;
  /** The box has the browser's control bar along its bottom: it stays uncovered. */
  clearOfControls?: boolean;
}

/** How long a player's status is in the page, empty, before its first wait is put in it. */
export const SAY_FIRST_MS = 100;
/** A later wait shorter than this is not said: a seek would repeat itself at every step. */
export const SAY_AGAIN_MS = 1_000;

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
 * middle a large spinner and words on a dark backing. It takes no clicks. It is only seen: put a `MediaStatus`
 * beside it, which stays in the page, to have it heard.
 */
export function MediaLoading({ words, compact = false, clearOfControls = false }: MediaLoadingProps): JSX.Element {
  return (
    <Over aria-hidden data-testid="media-loading" $clear={clearOfControls}>
      <Backing $compact={compact} $tight={clearOfControls}>
        <Ring side={compact ? tokens.control.sm : tokens.control.md} />
        {!compact && <span>{words}</span>}
      </Backing>
    </Over>
  );
}

const Said = styled('div')({ ...visuallyHidden });

/**
 * A player's wait, said: one polite `status` that is mounted with the player and whose text changes (a region added
 * already filled is often not announced). Give `words` while waiting, nothing otherwise.
 */
export function MediaStatus({ words }: { words?: string }): JSX.Element {
  const [said, setSaid] = useState('');
  const spoke = useRef(false);
  const saying = useRef(false);
  useEffect(() => {
    // New words within a wait, and its end, are told at once.
    const delay = words === undefined || saying.current ? 0 : spoke.current ? SAY_AGAIN_MS : SAY_FIRST_MS;
    const timer = setTimeout(() => {
      saying.current = words !== undefined;
      spoke.current ||= saying.current;
      setSaid(words ?? '');
    }, delay);
    return () => clearTimeout(timer);
  }, [words]);
  return (
    <Said role="status" aria-live="polite">
      {said}
    </Said>
  );
}
