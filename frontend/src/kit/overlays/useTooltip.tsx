import {
  useCallback,
  useEffect,
  useId,
  useRef,
  useState,
  type FocusEvent,
  type PointerEvent,
  type ReactNode,
} from 'react';
import { tokens } from '../../theme/generated/tokens';
import { TooltipPanel, type TooltipPlacement } from './TooltipPanel';

/** The keyboard-focus test, with a fallback for engines that lack `:focus-visible`. */
function isFocusVisible(element: Element): boolean {
  try {
    return element.matches(':focus-visible');
  } catch {
    return true;
  }
}

// How the person is using the page, shared by every trigger: one pair of document listeners, however many there are.
/** True from a touch press until the next key or non-touch press: a focus then is a tap, not the keyboard. */
let touched = false;
/** True while the last key or press was one that moves focus around (Tab, the arrows, Home, End). */
let navigated = false;
const NAVIGATION = new Set(['Tab', 'ArrowUp', 'ArrowDown', 'ArrowLeft', 'ArrowRight', 'Home', 'End']);
const watched = new WeakSet<Document>();

function watchInput(doc: Document): void {
  if (watched.has(doc)) return;
  watched.add(doc);
  doc.addEventListener(
    'pointerdown',
    (event: globalThis.PointerEvent) => {
      touched = event.pointerType === 'touch';
      navigated = false;
    },
    true,
  );
  doc.addEventListener(
    'keydown',
    (event: KeyboardEvent) => {
      touched = false;
      navigated = NAVIGATION.has(event.key);
    },
    true,
  );
}

export interface TooltipTriggerOptions {
  /** The words; without any there is no tooltip. */
  label: string | undefined;
  placement?: TooltipPlacement;
  onOpen?: () => void;
  /** What the control opens is showing: no tooltip, and none comes back until the pointer or focus returns. */
  blocked?: boolean;
  /**
   * Show on focus only when the person moved there with the keyboard (Tab, arrows, Home, End), not when focus was
   * put or returned there by the app. For the tooltips controls bring themselves: otherwise a dialog that focuses
   * its Close button would open one, and the first Escape would only close that.
   */
  navigationOnly?: boolean;
  /** A layer of the overlay stack, which takes the Escape (the `Tooltip` component). Otherwise Escape carries on. */
  layered?: boolean;
  /** The control is disabled: a tooltip that focus opened goes away (no blur may come). */
  disabled?: boolean;
  /** The element the panel sits beside; default: the one that got the event. */
  anchorOf?: () => Element | null;
}

/**
 * The behaviour of a tooltip without an element of its own: put `triggers` on the control and render `tooltip`
 * beside it (it is null, and costs nothing, until it shows).
 */
export function useTooltip({
  label,
  placement = 'top',
  onOpen,
  blocked = false,
  navigationOnly = false,
  layered = false,
  disabled = false,
  anchorOf,
}: TooltipTriggerOptions) {
  const id = useId();
  const [anchor, setAnchor] = useState<Element | null>(null);
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  // Hidden by Escape, a press or the open popup: hidden until the pointer or focus leaves the control. For a
  // control's own tooltip a new pointerenter clears it too: one disabled or moved may never have said it was left.
  const suppressed = useRef(false);
  const hovered = useRef(false);
  const focused = useRef(false);
  const openedByFocus = useRef(false);
  // Read when a pending timer fires.
  const blockedRef = useRef(blocked);
  blockedRef.current = blocked;

  const hide = useCallback(() => {
    clearTimeout(timer.current);
    setAnchor(null);
  }, []);
  const dismiss = useCallback(() => {
    suppressed.current = true;
    hide();
  }, [hide]);

  useEffect(() => watchInput(document), []);
  useEffect(() => () => clearTimeout(timer.current), []);
  useEffect(() => {
    if (!blocked) return;
    // Only a control still under the pointer or holding focus stays hidden afterwards.
    suppressed.current = hovered.current || focused.current;
    hide();
  }, [blocked, hide]);
  useEffect(() => {
    if (!disabled) return;
    // A disabled control holds no focus, whether or not it said so.
    focused.current = false;
    if (openedByFocus.current) {
      openedByFocus.current = false;
      suppressed.current = false;
      hide();
    }
  }, [disabled, hide]);

  // The anchor is read when the tooltip opens, so a child that swapped its element is followed.
  const show = (target: Element, byFocus: boolean) => {
    if (suppressed.current || blockedRef.current || !label) return;
    const next = anchorOf ? anchorOf() : target;
    if (next === null) return;
    openedByFocus.current = byFocus;
    setAnchor(next);
    onOpen?.();
  };
  const leave = () => {
    suppressed.current = false;
    openedByFocus.current = false;
    hide();
  };

  const triggers = {
    onPointerEnter: (event: PointerEvent<Element>) => {
      if (event.pointerType === 'touch') return;
      hovered.current = true;
      // Not the `Tooltip` component's: rule 4 keeps that one hidden until it has seen the pointer leave.
      if (!layered) suppressed.current = false;
      clearTimeout(timer.current);
      const target = event.currentTarget;
      timer.current = setTimeout(() => show(target, false), tokens.motion.slow);
    },
    onPointerLeave: () => {
      hovered.current = false;
      leave();
    },
    onFocus: (event: FocusEvent<Element>) => {
      focused.current = true;
      if (touched || (navigationOnly && !navigated) || !isFocusVisible(event.target)) return;
      clearTimeout(timer.current);
      show(event.currentTarget, true);
    },
    onBlur: () => {
      focused.current = false;
      leave();
    },
  };

  const open = anchor !== null && !blocked && Boolean(label);
  const tooltip: ReactNode = open ? (
    <TooltipPanel
      id={id}
      anchor={anchor}
      label={label as string}
      placement={placement}
      layered={layered}
      onDismiss={(escape) => (escape ? dismiss() : hide())}
    />
  ) : null;

  return { id, open, triggers, dismiss, tooltip };
}
