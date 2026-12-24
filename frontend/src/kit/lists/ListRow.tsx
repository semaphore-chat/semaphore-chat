import { useCallback, useId, useLayoutEffect, useRef, type JSX, type MouseEvent, type PointerEvent, type ReactNode, type Ref } from 'react';
import { styled } from '@mui/material/styles';
import { tokens } from '../../theme/generated/tokens';
import { hitSpacing, touchOutset } from '../controls/hitArea';
import { kitTheme } from '../theme/KitProvider';
import { TooltipDescriptionContext } from '../overlays/tooltipDescription';
import { reducedMotion } from '../overlays/surface';
import { mix } from '../theme/mix';
import { focusRing } from '../theme/states';
import { Icon } from '../display/Icon';
import { Spinner } from '../display/Spinner';
import { SurfaceContext, tintBase, useSurface, type Surface } from '../theme/onSurface';
import { transientProps } from '../theme/transientProps';
import { visuallyHidden } from '../theme/a11y';
import { assignRef } from '../behaviour/assignRef';
import {
  ROW_ATTRIBUTE,
  restoreTrailingTabOrder,
  rowFocusProps,
  takeTrailingOutOfTabOrder,
  TRAILING_ATTRIBUTE,
  type RowFocus,
} from '../behaviour/hosts/listFocus';
import { useCoarsePointer } from './useCoarsePointer';
import { useRowActions, type RowActionsRequest } from './useRowActions';

export interface ListRowProps {
  primary: string;
  /**
   * A role's name colour (`useRoleColour`) for `primary`. Not drawn on a selected, muted or disabled row.
   */
  primaryColour?: string;
  /** The rest of the first line, in the row's own ink: " · 14:05" after a coloured name. */
  primarySuffix?: string;
  /**
   * Both lines wrap instead of being cut, for words that must be read in full (a device's name). The row grows.
   */
  wrap?: boolean;
  /**
   * The second line: plain words, or kit content for a body that needs marks (a search result's match). It is one
   * line, cut with an ellipsis.
   */
  secondary?: ReactNode;
  leading?: ReactNode;
  trailing?: ReactNode;
  /**
   * Controls that show only while the row is hovered or something in it holds focus (Discord's gear on a channel),
   * at the end of the trailing slot. On a device without hover (touch) they always show. They stay in the
   * accessibility tree and the keyboard reaches them as it reaches `trailing`.
   */
  hoverTrailing?: ReactNode;
  /**
   * `hoverTrailing` takes `trailing`'s place while it shows, in the same room (Discord's close button over a time),
   * instead of keeping room of its own beside it. Without hover (touch) both show, side by side.
   */
  hoverReplaces?: boolean;
  /** `sm` is a compact one line; `md` is one line; `lg` has room for two. */
  size?: 'sm' | 'md' | 'lg';
  /** The current item: the solid accent pill. Sets `aria-current`. */
  selected?: boolean;
  /** Bolder primary line, in the full text colour; the row's name says ", unread". */
  unread?: boolean;
  /**
   * The same bold, full-colour primary line as `unread`, as a title (the call bar's room), with nothing added to
   * the name.
   */
  strong?: boolean;
  /**
   * What the trailing slot says, as words for the row's accessible name ("2 mentions", "admin"). `trailing` sits
   * beside the link or button, outside its name, so a Badge's or Pill's meaning would be lost to a keyboard list;
   * this puts it in: "clips, unread, 2 mentions", "Samira, admin, keeping the server warm".
   */
  trailingLabel?: string;
  /** Both lines dimmed. */
  muted?: boolean;
  disabled?: boolean;
  /** Renders a link. */
  href?: string;
  /** Renders a button. */
  onClick?: () => void;
  /**
   * The accessible name of the link or button, when its visible lines do not say what it does (a call bar's room
   * row that opens the call view: "Open call view, Squad Up"). The `secondary` line, no longer in the name, becomes
   * the description (`aria-describedby`), so it is still read. Ignored on a plain row.
   */
  label?: string;
  /**
   * A chevron at the end of the link or button (before `trailing`): a visible sign, on touch too, that the row
   * goes somewhere. Ignored on a plain row.
   */
  chevron?: boolean;
  /**
   * The link or button is working: what it opens is still loading (a tapped channel whose screen is a chunk on
   * its way). It says so to assistive technology (`aria-busy`) and shows a small spinner at its end, and it stays
   * focusable. A busy button ignores presses. Ignored on a plain or disabled row.
   */
  busy?: boolean;
  /**
   * The row has its own actions (a channel row's): a right-click, a touch long press, the context-menu key or
   * Shift+F10 ask for them, instead of the browser's menu. The screen shows them (a Menu, or a Sheet on touch).
   * Ignored on a plain or disabled row.
   */
  onOpenActions?: (request: RowActionsRequest) => void;
  ref?: Ref<HTMLElement>;
  id?: string;
  /**
   * Joins a keyboard list: `useListFocus(...).rowFocus(id)`. The row becomes one stop of the list's
   * roving Tab stop, and the controls in `trailing` leave the Tab order (Right and Left reach them).
   */
  focus?: RowFocus;
}

/** Marks the trailing slot, whose controls' touch areas stay inside the row. */
const SLOT_ATTRIBUTE = 'data-row-slot';

/** Marks the hover-only controls (`hoverTrailing`). */
const HOVER_ATTRIBUTE = 'data-row-hover';

/** A two-line row: `control.md` plus `space.xs` (44 px), tight enough for a member list. */
const LG_ROW_HEIGHT = tokens.control.md + tokens.space.xs;

interface LookProps {
  $size: 'sm' | 'md' | 'lg';
  $selected: boolean;
  $interactive: boolean;
  $disabled: boolean;
  $on: Surface;
  $actions?: boolean;
  /** Has `trailing`: with a control in it, a `md` row is the touch minimum high on a coarse pointer. */
  $trailing?: boolean;
}

/**
 * On a coarse pointer a control in the slot takes presses past its drawn edge only as far as the row reaches: further,
 * and it would take the presses on the edge of the control in the row above or below (the later row wins).
 */
function slotTouch($size: 'sm' | 'md' | 'lg', $trailing: boolean) {
  // What the row is at least high, on a coarse pointer.
  const tall = $size === 'lg' ? LG_ROW_HEIGHT : $size === 'sm' ? tokens.control.sm : $trailing ? tokens.layout.touchTarget : tokens.control.md;
  const limit = (drawn: number, outset: number) => {
    const within = `${-Math.max(0, Math.min(outset, (tall - drawn) / 2))}px`;
    return { top: within, bottom: within };
  };
  return {
    // Not for hover-only controls: a channel or voice room row keeps its height.
    ...($size === 'md' &&
      $trailing && {
        [`&:has([${SLOT_ATTRIBUTE}] :is(button, input, a):not([${HOVER_ATTRIBUTE}] *))`]: {
          minHeight: `${tokens.layout.touchTarget}px`,
        },
      }),
    [`& [${SLOT_ATTRIBUTE}] [data-kit-hit="sm"]::after`]: limit(tokens.control.sm, touchOutset('sm')),
    [`& [${SLOT_ATTRIBUTE}] [data-kit-hit="md"]::after`]: limit(tokens.control.md, touchOutset('md')),
    // A small Button's own outset (Button.tsx).
    [`& [${SLOT_ATTRIBUTE}] [data-kit-button="sm"]::after`]: limit(tokens.control.sm, (tokens.control.md - tokens.control.sm) / 2),
  };
}

/**
 * The whole row: background, hover and selection live here so a trailing slot sits inside the pill.
 * It is a stacking context (`zIndex: 0`) so the link or button's stretched layer can sit behind the
 * text yet above this background.
 */
const Wrapper = styled('div', { shouldForwardProp: transientProps })<LookProps>(
  ({ theme, $size, $selected, $interactive, $disabled, $on, $actions, $trailing = false }) => {
    const { palette } = kitTheme(theme);
    const under = $selected ? palette.accent : tintBase(palette, $on);
    return {
      ...reducedMotion,
      position: 'relative',
      zIndex: 0,
      display: 'flex',
      alignItems: 'center',
      boxSizing: 'border-box',
      width: '100%',
      minWidth: 0,
      gap: `${tokens.space.sm}px`,
      minHeight: `${$size === 'sm' ? tokens.control.sm : $size === 'md' ? tokens.control.md : LG_ROW_HEIGHT}px`,
      padding: `0 ${tokens.space.md}px 0 ${tokens.space.xs}px`,
      borderRadius: `${$size === 'lg' ? tokens.radius.card : tokens.radius.full}px`,
      background: $selected ? palette.accent : 'transparent',
      color: $selected ? palette.onAccent : palette.textSecondary,
      transition: `background-color ${tokens.motion.fast}ms`,
      // Hover is the row's (below). Pressed and the focus ring belong to the link or button (see `mainStyle`):
      // pressing a trailing control must not show the row as pressed.
      ...($disabled && { opacity: tokens.state.disabled }),
      // A long press is the row's: no callout for the link, and no text selection under a finger.
      ...($actions && { WebkitTouchCallout: 'none' }),
      '@media (pointer: coarse)': {
        ...slotTouch($size, $trailing),
        // A long press is the row's: no text selection under a finger.
        ...($actions && { userSelect: 'none' }),
      },
      // The hover-only controls: shown while the row is hovered or holds focus; always on a device without hover.
      [`&:hover [${HOVER_ATTRIBUTE}], &:focus-within [${HOVER_ATTRIBUTE}]`]: { opacity: 1 },
      '@media (hover: hover)': {
        ...($interactive &&
          !$disabled && {
            '&:hover': {
              background: mix(
                palette.text,
                under,
                $selected ? tokens.state.hoverOnFill : tokens.state.hover,
              ),
            },
          }),
        [`&:hover [${REST_ATTRIBUTE}], &:focus-within [${REST_ATTRIBUTE}]`]: { opacity: 0 },
        // Hidden controls lying over the trailing content take no press: it goes to the row.
        [`[${REST_ATTRIBUTE}] + [${HOVER_ATTRIBUTE}]`]: { pointerEvents: 'none' },
        [`&:hover [${HOVER_ATTRIBUTE}], &:focus-within [${HOVER_ATTRIBUTE}]`]: { pointerEvents: 'auto' },
        // Not for the finger whose tap is what shows them (see `coverProps`).
        [`&[${COVERED_ATTRIBUTE}] [${REST_ATTRIBUTE}] + [${HOVER_ATTRIBUTE}]`]: { pointerEvents: 'none' },
      },
    };
  },
);

/** `trailing` while the hover-only controls can take its place (`hoverReplaces`). */
const REST_ATTRIBUTE = 'data-row-rest';

/** On the row: a finger came down while the hover-only controls were hidden. */
const COVERED_ATTRIBUTE = 'data-row-covered';

const uncover = (event: PointerEvent<HTMLElement>) => {
  if (event.pointerType === 'mouse') event.currentTarget.removeAttribute(COVERED_ATTRIBUTE);
};

/**
 * A tap hovers the row before the browser picks what was pressed, so the controls it reveals would take that very
 * tap. A finger that comes down on a row not yet showing them keeps them out of reach until the next one, or until
 * a mouse moves over the row.
 */
const coverProps = {
  onPointerDownCapture: (event: PointerEvent<HTMLElement>) => {
    uncover(event);
    if (event.pointerType !== 'touch') return;
    const row = event.currentTarget;
    row.toggleAttribute(COVERED_ATTRIBUTE, !row.matches(':hover, :focus-within'));
  },
  onPointerMoveCapture: uncover,
};

/** `trailing` and the hover-only controls in one cell, so the wider of the two sets the room. */
const Swap = styled('span')({
  display: 'inline-flex',
  alignItems: 'center',
  justifyContent: 'flex-end',
  gap: `${tokens.space.xs}px`,
  '@media (hover: hover)': {
    display: 'inline-grid',
    justifyItems: 'end',
    '& > *': { gridArea: '1 / 1' },
  },
});

const Rest = styled('span')({ display: 'inline-flex', alignItems: 'center' });

const HoverSlot = styled('span')({
  display: 'inline-flex',
  alignItems: 'center',
  gap: `${tokens.space['2xs']}px`,
  '@media (hover: hover)': { opacity: 0 },
  // As the trailing slot's, over its narrower gap.
  '@media (pointer: coarse)': hitSpacing(tokens.space['2xs']),
});

const mainStyle = (theme: Parameters<typeof kitTheme>[0], interactive: boolean, on: Surface) => {
  const { palette } = kitTheme(theme);
  // Pressed tint over the row's own colour. Selected is on the accent pill: its pressed tint is the on-fill one.
  const pressed = (selected: boolean) =>
    mix(palette.text, selected ? palette.accent : tintBase(palette, on), selected ? tokens.state.pressedOnFill : tokens.state.pressed);
  return {
    display: 'flex',
    alignItems: 'center',
    flex: '1 1 auto',
    minWidth: 0,
    alignSelf: 'stretch',
    gap: `${tokens.space.sm}px`,
    boxSizing: 'border-box',
    margin: 0,
    padding: 0,
    border: 'none',
    background: 'none',
    borderRadius: 'inherit',
    color: 'inherit',
    font: 'inherit',
    textAlign: 'start',
    textDecoration: 'none',
    cursor: interactive ? 'pointer' : 'default',
    '&:focus-visible': { outline: 'none' },
    '&:disabled, &[aria-disabled="true"]': { cursor: 'default' },
    // The stretched layer: it covers the whole row (padding, gaps and all), so a press anywhere on the
    // row is a press on this link or button. It sits behind the row's text (`zIndex: -1` inside the
    // wrapper's stacking context) and behind the trailing slot, which is positioned above it. It also
    // carries the pressed tint and the focus ring, so both outline the whole pill.
    ...(interactive && {
      '&::after': {
        content: '""',
        position: 'absolute',
        inset: 0,
        zIndex: -1,
        borderRadius: 'inherit',
      },
      '&:active::after': { background: pressed(false) },
      '&[aria-current]:active::after': { background: pressed(true) },
      '&:focus-visible::after': focusRing(palette, -tokens.border.focus),
      // On the accent pill a ring in the focus colour does not show (they are the same hue), and an outer ring
      // is clipped by a scrolling list. So a selected row's ring is the on-accent ink, a ring's width further in.
      '&[aria-current]:focus-visible::after': {
        ...focusRing(palette, -2 * tokens.border.focus),
        outlineColor: palette.onAccent,
      },
      '&:disabled::after, &[aria-disabled="true"]::after': { display: 'none' },
    }),
  } as const;
};

const mainOptions = { shouldForwardProp: transientProps };
const Anchor = styled('a', mainOptions)<{ $on: Surface }>(({ theme, $on }) => mainStyle(theme, true, $on));
const Button = styled('button', mainOptions)<{ $on: Surface }>(({ theme, $on }) => mainStyle(theme, true, $on));
const Plain = styled('div', mainOptions)<{ $on: Surface }>(({ theme, $on }) => mainStyle(theme, false, $on));

const Leading = styled('span')({
  display: 'inline-flex',
  alignItems: 'center',
  justifyContent: 'center',
  flexShrink: 0,
  // Keeps the text column aligned whether the slot holds an icon or an avatar.
  minWidth: `${tokens.avatar.sm}px`,
});

const Trailing = styled('span')({
  // Above the row's stretched layer, so its own controls take their own presses.
  position: 'relative',
  display: 'inline-flex',
  alignItems: 'center',
  // A long tag (a role written out in full) gives way with an ellipsis instead of squeezing the name: the slot
  // takes at most half the row (a Pill cuts its own label; badges and buttons are far narrower than that). It never
  // shrinks below its content otherwise: the name gives way first.
  flex: '0 0 auto',
  minWidth: 0,
  maxWidth: '50%',
  gap: `${tokens.space.xs}px`,
  '& > *': { minWidth: 0 },
  // Icon buttons side by side: room for both touch areas (IconButton).
  '@media (pointer: coarse)': hitSpacing(tokens.space.xs),
});

/** Words for the accessible name only (the row's state, the trailing slot's meaning). */
const Hidden = styled('span')({ ...visuallyHidden });

/** The chevron's slot: at the end of the link or button, never shrunk. */
const Chevron = styled('span')({
  display: 'inline-flex',
  alignItems: 'center',
  flexShrink: 0,
});

const Column = styled('span')({
  display: 'flex',
  flexDirection: 'column',
  flex: '1 1 auto',
  minWidth: 0,
});

interface LineProps {
  $weight: number;
  $type: 'body' | 'meta';
  $tone: 'row' | 'strong' | 'dim';
  $wrap: boolean;
}

const Line = styled('span', { shouldForwardProp: transientProps })<LineProps>(
  ({ theme, $type, $weight, $tone, $wrap }) => {
    const { palette } = kitTheme(theme);
    const style = tokens.text[$type];
    return {
      display: 'block',
      minWidth: 0,
      overflow: 'hidden',
      textOverflow: 'ellipsis',
      whiteSpace: $wrap ? 'normal' : 'nowrap',
      ...($wrap && { overflowWrap: 'anywhere' }),
      fontFamily: theme.typography.fontFamily,
      fontSize: `${style.size}px`,
      lineHeight: `${style.line}px`,
      fontWeight: $weight,
      // `row` takes the row's own colour: secondary text, or the on-accent ink when selected.
      color: $tone === 'dim' ? palette.textDim : $tone === 'strong' ? palette.text : 'inherit',
    };
  },
);

/**
 * A row in a list of channels, people or places. A link with `href`, a button
 * with `onClick`, plain content with neither; the whole row is the hit area.
 * `trailing` sits beside the link or button, never inside it, so it can hold
 * its own buttons. `selected` is the solid accent pill.
 */
export function ListRow({
  primary,
  primaryColour,
  primarySuffix,
  wrap = false,
  secondary,
  leading,
  trailing,
  hoverTrailing,
  hoverReplaces = false,
  size = 'md',
  selected = false,
  unread = false,
  strong = false,
  trailingLabel,
  muted = false,
  disabled = false,
  href,
  onClick,
  label,
  chevron = false,
  busy = false,
  onOpenActions,
  ref,
  id,
  focus,
}: ListRowProps): JSX.Element {
  const on = useSurface();
  // Only a link or a button joins a keyboard list: a plain row is not interactive, so `focus` is ignored there.
  const roving = href !== undefined || onClick !== undefined ? rowFocusProps(focus) : undefined;
  const rovingOn = roving !== undefined;
  const hasTrailing = trailing !== undefined || hoverTrailing !== undefined;
  const trailingRef = useRef<HTMLSpanElement>(null);
  const coarse = useCoarsePointer();
  useLayoutEffect(() => {
    const slot = trailingRef.current;
    if (!rovingOn || slot === null) return undefined;
    takeTrailingOutOfTabOrder(slot);
    // A control can mount in the slot, or remount through its own state, without this row rendering again.
    if (typeof MutationObserver === 'undefined') return () => restoreTrailingTabOrder(slot);
    const observer = new MutationObserver(() => takeTrailingOutOfTabOrder(slot));
    observer.observe(slot, { childList: true, subtree: true, attributes: true, attributeFilter: ['tabindex'] });
    return () => {
      observer.disconnect();
      restoreTrailingTabOrder(slot);
    };
  }, [rovingOn, hasTrailing]);
  const rovingRef = roving?.ref;
  const mainElement = useRef<HTMLElement | null>(null);
  const actionable = onOpenActions !== undefined && !disabled && (href !== undefined || onClick !== undefined);
  const actions = useRowActions({
    onOpenActions: actionable ? onOpenActions : undefined,
    main: mainElement,
  });
  // Stable, so neither the caller's ref nor the list's is detached and attached again on every render.
  const mainRef = useCallback(
    (element: HTMLElement | null) => {
      mainElement.current = element;
      assignRef(ref, element);
      rovingRef?.(element);
    },
    [ref, rovingRef],
  );
  const handleClick = (event: MouseEvent<HTMLElement>) => {
    if (busy) return;
    roving?.onClick(event);
    onClick?.();
  };
  // A disabled row gets no tabindex: it stays out of reach of the mouse and the keyboard, as before.
  const focusProps = roving === undefined || disabled ? {} : { tabIndex: roving.tabIndex };
  const current = selected ? (href !== undefined ? 'page' : 'true') : undefined;
  // Selected keeps the on-accent ink whatever else is set.
  const tone = (dim: boolean, strong: boolean): 'row' | 'strong' | 'dim' =>
    selected ? 'row' : dim ? 'dim' : strong ? 'strong' : 'row';
  const interactive = href !== undefined || onClick !== undefined;
  const working = busy && interactive && !disabled;
  // Words for the name only: ", unread" and the trailing slot's meaning, then a comma before the second line.
  const spokenParts = [unread && !selected ? 'unread' : '', trailingLabel ?? ''].filter((part) => part !== '');
  const spokenState =
    spokenParts.length === 0 ? '' : `, ${spokenParts.join(', ')}${secondary !== undefined ? ',' : ''}`;
  // The one naming rule: without a label the name is the visible lines plus the spoken state. With one, `label`
  // replaces the visible lines in the name, the spoken state (", unread", the trailing meaning) is appended, and the
  // secondary line describes the link or button instead.
  const labelName = label === undefined ? undefined : [label, ...spokenParts].join(', ');
  const secondaryId = useId();
  const describes = interactive && label !== undefined && secondary !== undefined;
  const describedBy = describes ? secondaryId : undefined;

  const content = (
    <>
      {leading !== undefined && <Leading>{leading}</Leading>}
      <Column style={wrap ? { paddingBlock: tokens.space.xs } : undefined}>
        <Line
          $type="body"
          $wrap={wrap}
          $weight={unread || strong ? tokens.text.bodyStrong.weight : tokens.text.body.weight}
          $tone={tone(muted, (unread || strong) && !selected)}
        >
          {primaryColour && !selected && !muted && !disabled ? <span style={{ color: primaryColour }}>{primary}</span> : primary}
          {primarySuffix}
          {spokenState !== '' && <Hidden>{spokenState}</Hidden>}
        </Line>
        {secondary !== undefined && (
          <Line id={describes ? secondaryId : undefined} $type="meta" $wrap={wrap} $weight={tokens.text.meta.weight} $tone={tone(muted, false)}>
            {secondary}
          </Line>
        )}
      </Column>
      {working && (
        <Chevron>
          <Spinner size="sm" />
        </Chevron>
      )}
      {chevron && interactive && !working && (
        <Chevron>
          <Icon name="ChevronRight" size="sm" tone="secondary" />
        </Chevron>
      )}
    </>
  );

  let main: JSX.Element;
  if (href !== undefined && !disabled) {
    main = (
      <Anchor
        ref={mainRef}
        id={id}
        href={href}
        aria-label={labelName}
        aria-describedby={describedBy}
        aria-current={current}
        aria-busy={working || undefined}
        // A finger's long press on a link would otherwise start dragging it; a mouse still drags it.
        draggable={actionable && coarse ? false : undefined}
        $on={on}
        {...focusProps}
        onClick={roving === undefined ? undefined : roving.onClick}
      >
        {content}
      </Anchor>
    );
  } else if (href !== undefined) {
    // A disabled link has no destination: not focusable, not navigable.
    main = (
      <Anchor
        ref={mainRef}
        id={id}
        role="link"
        aria-disabled="true"
        aria-label={labelName}
        aria-describedby={describedBy}
        aria-current={current}
        $on={on}
        {...focusProps}
        onClick={(event: MouseEvent) => event.preventDefault()}
      >
        {content}
      </Anchor>
    );
  } else if (onClick !== undefined) {
    main = (
      <Button
        ref={mainRef}
        id={id}
        type="button"
        disabled={disabled}
        aria-label={labelName}
        aria-describedby={describedBy}
        aria-current={current}
        aria-busy={working || undefined}
        $on={on}
        {...focusProps}
        onClick={roving === undefined && !working ? onClick : handleClick}
      >
        {content}
      </Button>
    );
  } else {
    main = (
      <Plain
        ref={mainRef}
        id={id}
        aria-current={current}
        $on={on}
        {...focusProps}
        onClick={roving === undefined ? undefined : roving.onClick}
      >
        {content}
      </Plain>
    );
  }

  return (
    <Wrapper
      $size={size}
      $selected={selected}
      $interactive={interactive}
      $disabled={disabled}
      $on={on}
      $actions={actionable}
      $trailing={trailing !== undefined}
      {...(roving !== undefined && { [ROW_ATTRIBUTE]: '' })}
      {...actions}
      {...(hoverReplaces && coverProps)}
    >
      {/* A selected row is the accent pill; an unselected one keeps the layer around it. */}
      <SurfaceContext value={selected ? 'accent' : on}>
        {main}
        {hasTrailing && (
          // A Tooltip around the row describes its link or button, not a control in the slot.
          <TooltipDescriptionContext value={null}>
            <Trailing ref={trailingRef} {...{ [SLOT_ATTRIBUTE]: '' }} {...(roving !== undefined && { [TRAILING_ATTRIBUTE]: '' })}>
              {hoverReplaces && trailing !== undefined && hoverTrailing !== undefined ? (
                <Swap>
                  <Rest {...{ [REST_ATTRIBUTE]: '' }}>{trailing}</Rest>
                  <HoverSlot {...{ [HOVER_ATTRIBUTE]: '' }}>{hoverTrailing}</HoverSlot>
                </Swap>
              ) : (
                <>
                  {trailing}
                  {hoverTrailing !== undefined && <HoverSlot {...{ [HOVER_ATTRIBUTE]: '' }}>{hoverTrailing}</HoverSlot>}
                </>
              )}
            </Trailing>
          </TooltipDescriptionContext>
        )}
      </SurfaceContext>
    </Wrapper>
  );
}
