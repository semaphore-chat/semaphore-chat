import { useContext, useEffect, useRef, type JSX, type RefObject } from 'react';
import Popper from '@mui/material/Popper';
import { styled } from '@mui/material/styles';
import { tokens } from '../../theme/generated/tokens';
import { useBehaviourHost } from '../behaviour/hosts/hostContext';
import { LayerContext, useOverlayLayer } from '../behaviour/hosts/overlay';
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

/** The explicit `Tooltip`: a layer of the overlay stack, so it takes the Escape (rule 4). */
function TooltipLayer({ panel, onDismiss }: { panel: RefObject<HTMLDivElement | null>; onDismiss: (escape: boolean) => void }): null {
  // Escape (wherever focus is) and a closing owner layer come from the stack.
  // The tooltip closes itself on leave and blur, and reports it by closing.
  useOverlayLayer({
    kind: 'tooltip',
    open: true,
    panel,
    onRequestClose: (reason) => onDismiss(reason === 'escape'),
  });
  return null;
}

/**
 * A tooltip a control brings itself is not a layer: Escape closes it and carries on to the dialog, panel or
 * screen underneath. It also closes with the layer the control is in.
 */
function PassiveDismissal({ onDismiss }: { onDismiss: (escape: boolean) => void }): null {
  const { overlay } = useBehaviourHost();
  const owner = useContext(LayerContext);
  const latest = useRef(onDismiss);
  latest.current = onDismiss;
  useEffect(() => {
    const keydown = (event: KeyboardEvent) => {
      if (event.key === 'Escape' && !event.isComposing && event.keyCode !== 229) latest.current(true);
    };
    // Capture: seen even when what has focus stops the key.
    overlay.doc.addEventListener('keydown', keydown, true);
    const unsubscribe = overlay.machine.subscribe(() => {
      if (owner !== null && !overlay.machine.getState().layers.some((layer) => layer.id === owner)) {
        latest.current(false);
      }
    });
    return () => {
      overlay.doc.removeEventListener('keydown', keydown, true);
      unsubscribe();
    };
  }, [overlay, owner]);
  return null;
}

/** The panel, mounted only while the tooltip shows. */
export function TooltipPanel({
  id,
  anchor,
  label,
  placement,
  layered,
  onDismiss,
}: {
  id: string;
  anchor: Element;
  label: string;
  placement: TooltipPlacement;
  layered: boolean;
  onDismiss: (escape: boolean) => void;
}): JSX.Element {
  const container = useOverlayContainer();
  const panel = useRef<HTMLDivElement>(null);
  return (
    <>
      {layered ? <TooltipLayer panel={panel} onDismiss={onDismiss} /> : <PassiveDismissal onDismiss={onDismiss} />}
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
    </>
  );
}
