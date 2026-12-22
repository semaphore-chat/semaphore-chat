import { useRef, type JSX } from 'react';
import Popper from '@mui/material/Popper';
import { styled } from '@mui/material/styles';
import { tokens } from '../../theme/generated/tokens';
import { useOverlayLayer } from '../behaviour/hosts/overlay';
import { kitTheme } from '../theme/KitProvider';
import { SurfaceContext } from '../theme/onSurface';
import { useOverlayContainer } from './overlayContainer';
import { ANCHOR_GAP, layerIndex } from './surface';

export type TooltipPlacement = 'top' | 'bottom' | 'left' | 'right';

const Panel = styled('div')(({ theme }) => {
  const { palette } = kitTheme(theme);
  return {
    boxSizing: 'border-box',
    maxWidth: `calc(100vw - ${2 * tokens.layout.gutter}px)`,
    padding: `${tokens.space.xs}px ${tokens.space.sm}px`,
    borderRadius: `${tokens.radius.sm}px`,
    // Inverted, so it reads on any surface.
    background: palette.text,
    color: palette.ground,
    fontFamily: theme.typography.fontFamily,
    fontSize: `${tokens.text.small.size}px`,
    lineHeight: `${tokens.text.small.line}px`,
    fontWeight: tokens.text.small.weight,
    overflowWrap: 'anywhere',
  };
});

/** The panel, mounted only while the tooltip shows: a layer of the overlay stack. */
export function TooltipPanel({
  id,
  anchor,
  label,
  placement,
  onDismiss,
}: {
  id: string;
  anchor: Element;
  label: string;
  placement: TooltipPlacement;
  onDismiss: (escape: boolean) => void;
}): JSX.Element {
  const container = useOverlayContainer();
  const panel = useRef<HTMLDivElement>(null);
  // Escape (wherever focus is) and a closing owner layer come from the stack.
  // The tooltip closes itself on leave and blur, and reports it by closing.
  useOverlayLayer({
    kind: 'tooltip',
    open: true,
    panel,
    onRequestClose: (reason) => onDismiss(reason === 'escape'),
  });
  return (
    <Popper
      id={id}
      open
      anchorEl={anchor}
      container={container}
      placement={placement}
      modifiers={[
        { name: 'offset', options: { offset: [0, ANCHOR_GAP] } },
        { name: 'preventOverflow', options: { padding: tokens.layout.gutter } },
      ]}
      // Hover must pass through to what is underneath, and the tooltip never takes focus.
      sx={(theme) => ({ pointerEvents: 'none', zIndex: layerIndex(theme, 'tooltip') })}
    >
      <SurfaceContext value="surface">
        <Panel ref={panel}>{label}</Panel>
      </SurfaceContext>
    </Popper>
  );
}
