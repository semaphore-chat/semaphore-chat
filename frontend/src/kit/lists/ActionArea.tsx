import { useRef, type JSX, type MouseEvent, type ReactNode } from 'react';
import { styled } from '@mui/material/styles';
import { tokens } from '../../theme/generated/tokens';
import { kitTheme } from '../theme/KitProvider';
import { reducedMotion } from '../overlays/surface';
import { mix } from '../theme/mix';
import { focusRing } from '../theme/states';
import { tintBase, useSurface, type Surface } from '../theme/onSurface';
import { transientProps } from '../theme/transientProps';
import { useRowActions, type RowActionsRequest } from './useRowActions';

export interface ActionAreaProps {
  /** Names the button: what pressing it offers ("Options for Kim"). */
  label: string;
  /**
   * A click, a right-click, a touch long press, Enter, Space, the context-menu key or Shift+F10 ask for the actions,
   * as a ListRow's `onOpenActions`. A click says `pointer` with its point; Enter and Space say `keyboard`.
   */
  onOpenActions: (request: RowActionsRequest) => void;
  /** Plain content, with no controls of its own: the whole of it is the button. */
  children: ReactNode;
}

const Root = styled('div', { shouldForwardProp: transientProps })<{ $on: Surface }>(({ theme, $on }) => {
  const { palette } = kitTheme(theme);
  return {
    ...reducedMotion,
    position: 'relative',
    zIndex: 0,
    minWidth: 0,
    borderRadius: `${tokens.radius.full}px`,
    transition: `background-color ${tokens.motion.fast}ms`,
    WebkitTouchCallout: 'none',
    '@media (pointer: coarse)': { userSelect: 'none' },
    '@media (hover: hover)': { '&:hover': { background: mix(palette.text, tintBase(palette, $on), tokens.state.hover) } },
  };
});

/** Covers the content, behind it, so a press anywhere on the area is a press on the button. */
const Press = styled('button')(({ theme }) => ({
  position: 'absolute',
  inset: 0,
  zIndex: -1,
  margin: 0,
  padding: 0,
  border: 'none',
  background: 'none',
  borderRadius: 'inherit',
  cursor: 'pointer',
  '&:focus-visible': focusRing(kitTheme(theme).palette, -tokens.border.focus),
}));

/** Text and marks over the button let the pointer through to it. */
const Content = styled('div')({ pointerEvents: 'none' });

/**
 * A custom compact row or block that only offers actions, where a ListRow's shape does not fit (a person under a
 * voice room). It draws nothing but the hover tint and the focus ring.
 */
export function ActionArea({ label, onOpenActions, children }: ActionAreaProps): JSX.Element {
  const on = useSurface();
  const button = useRef<HTMLButtonElement>(null);
  const actions = useRowActions({ onOpenActions, main: button });
  const onClick = (event: MouseEvent<HTMLButtonElement>) => {
    const anchor = event.currentTarget;
    // A click the keyboard made (Enter, Space) has no point.
    if (event.detail === 0) onOpenActions({ via: 'keyboard', anchor });
    else onOpenActions({ via: 'pointer', x: event.clientX, y: event.clientY, anchor });
  };
  return (
    <Root $on={on} {...actions}>
      <Press ref={button} type="button" aria-label={label} aria-haspopup="dialog" onClick={onClick} />
      <Content>{children}</Content>
    </Root>
  );
}
