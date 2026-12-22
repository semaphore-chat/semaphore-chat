import { useCallback, useEffect, useMemo, useRef, type JSX, type ReactElement } from 'react';
import { styled } from '@mui/material/styles';
import { TooltipDescriptionContext, type TooltipDescription } from './tooltipDescription';
import { useTooltip } from './useTooltip';

export interface TooltipProps {
  /** The text; never interactive content. */
  label: string;
  /** One element. It keeps its own accessible name; the tooltip only describes it. */
  children: ReactElement;
  placement?: 'top' | 'bottom' | 'left' | 'right';
  /** Called each time the tooltip actually opens (not on a hover that never lasts, or a touch). */
  onOpen?: () => void;
}

/** Never rendered into layout: the wrapper only catches the child's events as they bubble. */
const Wrapper = styled('span')({ display: 'contents' });

const FOCUSABLE =
  'a[href], button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])';

/**
 * A text hint for a control, a layer of the overlay stack. It opens after a
 * short delay on a mouse or pen hover and at once on keyboard focus; a touch,
 * even into a text field, never opens it. Blur and the pointer leaving close
 * it. Escape closes it and goes no further (the stack's rule), and it then
 * stays hidden until the pointer or focus leaves the control and comes back.
 * While open, the control is linked to it with `aria-describedby`.
 *
 * Kit controls take no extra props, so the link goes through an internal
 * context: the control puts the tooltip's id next to its own description on the
 * element that takes focus. A child that is not a kit control gets the id
 * written to its DOM element, merged into what is there and taken out again on
 * close. A disabled control cannot take focus and may not show a hover tooltip;
 * put the hint in text beside it instead (IconButton brings its own tooltip,
 * which does show on hover while disabled). The panel is not hoverable.
 */
export function Tooltip({ label, children, placement = 'top', onOpen }: TooltipProps): JSX.Element {
  const wrapper = useRef<HTMLSpanElement>(null);
  // How many kit controls inside wire the description themselves.
  const claims = useRef(0);
  const anchorOf = () => {
    const first = wrapper.current?.firstElementChild;
    return first instanceof HTMLElement ? first : null;
  };
  const { id, open, triggers, tooltip } = useTooltip({ label, placement, onOpen, anchorOf, layered: true });

  const claim = useCallback(() => {
    claims.current += 1;
    return () => {
      claims.current -= 1;
    };
  }, []);
  const description = useMemo<TooltipDescription>(
    () => ({ id: open ? id : undefined, claim }),
    [open, id, claim],
  );

  // For a child that is not a kit control: merge the id into the focusable
  // element's description and take only that id out on close.
  useEffect(() => {
    const anchor = open ? anchorOf() : null;
    if (anchor === null || claims.current > 0) {
      return undefined;
    }
    const target = anchor.matches(FOCUSABLE) ? anchor : (anchor.querySelector<HTMLElement>(FOCUSABLE) ?? anchor);
    const ids = (target.getAttribute('aria-describedby') ?? '').split(/\s+/).filter(Boolean);
    if (ids.includes(id)) {
      return undefined;
    }
    target.setAttribute('aria-describedby', [...ids, id].join(' '));
    return () => {
      const left = (target.getAttribute('aria-describedby') ?? '').split(/\s+/).filter((token) => token !== '' && token !== id);
      if (left.length === 0) {
        target.removeAttribute('aria-describedby');
      } else {
        target.setAttribute('aria-describedby', left.join(' '));
      }
    };
  }, [open, id]);

  return (
    <Wrapper ref={wrapper} {...triggers}>
      <TooltipDescriptionContext value={description}>{children}</TooltipDescriptionContext>
      {tooltip}
    </Wrapper>
  );
}
