import {
  useEffect,
  useId,
  useRef,
  useState,
  type FocusEvent,
  type FocusEventHandler,
  type JSX,
  type KeyboardEvent,
  type KeyboardEventHandler,
  type MouseEvent,
  type PointerEvent,
  type ReactNode,
  type Ref,
} from 'react';
import { styled } from '@mui/material/styles';
import { tokens } from '../../theme/generated/tokens';
import { GHOST_CLICK_MS, KEY_ECHO_MS, LONG_PRESS_MS, LONG_PRESS_SLOP, NESTED_CONTROL, within } from '../behaviour/press';
import { kitTheme } from '../theme/KitProvider';
import { mix } from '../theme/mix';
import { focusRing } from '../theme/states';
import { SurfaceContext, tintBase, useSurface, type Surface } from '../theme/onSurface';
import { transientProps } from '../theme/transientProps';
import { visuallyHidden } from '../theme/a11y';
import { reducedMotion } from '../overlays/surface';
import { Avatar } from '../display/Avatar';
import { Icon } from '../display/Icon';
import { Pill } from '../display/Pill';
import { Button } from '../controls/Button';
import { RowTabScopeContext } from './rowTabScope';
import { RowTintedContext } from './rowTint';

export type MessageState = 'sent' | 'pending' | 'failed';

/** How the actions were asked for, so the screen can choose a Sheet (touch) or a Menu, and buzz on touch. */
export type OpenActionsVia = 'touch' | 'pointer' | 'keyboard';

/**
 * What `onOpenActions` is told: how the actions were asked for and, for a pointer (right-click) or a touch long
 * press, where, in viewport coordinates (`clientX`/`clientY`), so a menu can open at the cursor or finger. A
 * keyboard or screen-reader request has no point: anchor the menu to the row.
 */
export type OpenActionsRequest = { via: 'touch' | 'pointer'; x: number; y: number } | { via: 'keyboard' };

/** What the message list's roving focus needs on a row (the list core owns which row is the Tab stop). */
export interface MessageRowFocus {
  /** This row is the list's one Tab stop (`tabIndex` 0); every other row is -1, still focusable by the list. */
  tabStop: boolean;
  onKeyDown?: KeyboardEventHandler<HTMLElement>;
  onFocus?: FocusEventHandler<HTMLElement>;
}

export interface MessageRowProps {
  /** Who wrote it. Shown on the first row of a group; read on every row. */
  author: string;
  /** A small neutral pill after the name ("APP"), so a post by an integration is not taken for a person's. */
  tag?: string;
  /** The author's role name colour (`useRoleColour`); the name takes `text` on a mentioned or highlighted row. */
  authorColour?: string;
  avatarSrc?: string;
  /** The author's own colour, `#rrggbb`, for the avatar. */
  avatarColour?: string;
  /** The short time shown: "8:19 PM", "Yesterday 8:19 PM". */
  time: string;
  /** The machine-readable time (ISO 8601) for `<time dateTime>`. */
  dateTime?: string;
  /** The full date and time, read and shown as the time's tooltip: "Monday 3 March 2026, 8:19 PM". */
  timeLabel?: string;
  /** A follow-on message from the same author: no avatar or name line; the time shows in the gutter on hover and focus. */
  continued?: boolean;
  /** It mentions the reader: an accent rail and tint. */
  mentioned?: boolean;
  /** The jump target (a link to this message, a search result): a stronger accent tint while set. */
  highlighted?: boolean;
  /** `pending`: on its way, dimmed, "Sending…". `failed`: not sent, with Retry and Delete when given. */
  state?: MessageState;
  /**
   * Why a `failed` message was not sent, shown in place of "Not sent": the server's reason, or "Timed out until
   * 8:40 PM".
   */
  failedReason?: string;
  /** A retry of a `failed` message is on its way: Retry is busy (`aria-busy`, `aria-disabled`) and ignores presses. */
  retrying?: boolean;
  /** Shows "(edited)" after the time. */
  edited?: boolean;
  /** Shows the pin mark after the time. */
  pinned?: boolean;
  /** The reply quote, above the body. */
  quote?: ReactNode;
  /** The words: a `MessageText`, or an inline editing `Composer` (`inline`, `mode="save"`). */
  body?: ReactNode;
  attachments?: ReactNode;
  /** `ReactionChip`s; they wrap onto more lines. */
  reactions?: ReactNode;
  /** Under everything: the thread replies link. */
  footer?: ReactNode;
  /**
   * A toolbar of `IconButton`s at the row's top end, shown on hover and while focus is in the row. Hidden, it is
   * not there at all (`visibility: hidden`): Tab does not walk it and a tap cannot hit it. On a device that cannot
   * hover it is never shown: the actions come from `onOpenActions` (long press, the context-menu key).
   */
  actions?: ReactNode;
  /**
   * The row's actions were asked for: a long press on touch, a right-click, or Enter, the context-menu key (or
   * Shift+F10, or a screen reader's "show menu") on the row itself. The native menu is suppressed, except on a field
   * (paste and select stay native) and for a long press on a link or button inside the row (copy link).
   */
  onOpenActions?: (request: OpenActionsRequest) => void;
  /** The name (and avatar) opens the author's profile. Without it the name is plain text. */
  onOpenAuthor?: () => void;
  onRetry?: () => void;
  /** What `onRetry`'s button says ("Retry"). */
  retryLabel?: string;
  /** More ways out of a `failed` message, between Retry and Delete: `Button`s of size `sm`. */
  failedActions?: ReactNode;
  /** Retry's look: `soft` where the other ways out are filled too. */
  retryVariant?: 'text' | 'soft';
  /** `muted`: the message is only waiting for something, so no danger colour and no icon. */
  failedTone?: 'danger' | 'muted';
  onDelete?: () => void;
  focus?: MessageRowFocus;
  ref?: Ref<HTMLDivElement>;
  id?: string;
}

export { GHOST_CLICK_MS, LONG_PRESS_MS };

/** A field: its context menu (paste, select) is always the browser's. */
const EDITABLE = 'input, textarea, [contenteditable]:not([contenteditable="false"])';

interface RootProps {
  $continued: boolean;
  $mentioned: boolean;
  $highlighted: boolean;
  $on: Surface;
}

/** A revealed quiet part: visible at once (so Tab can reach it), then fading in. */
const shown = { opacity: 1, visibility: 'visible', transitionDelay: '0s' } as const;

/**
 * A quiet part at rest: faded out and then not there at all (no Tab stop, no tap target). Visibility flips at the
 * end of the fade, also with reduced motion (which drops only the fade): when a Menu opened from the toolbar
 * closes, the overlay returns focus to its trigger after the trigger stops being `aria-expanded`, and the toolbar
 * must still be there to take it.
 */
const hidden = {
  opacity: 0,
  visibility: 'hidden',
  transition: `opacity ${tokens.motion.fast}ms, visibility 0s linear ${tokens.motion.fast}ms`,
  '@media (prefers-reduced-motion: reduce)': { transition: `visibility 0s linear ${tokens.motion.fast}ms` },
} as const;

const Root = styled('div', { shouldForwardProp: transientProps })<RootProps>(
  ({ theme, $continued, $mentioned, $highlighted, $on }) => {
    const { palette } = kitTheme(theme);
    const under = tintBase(palette, $on);
    const rest = $highlighted
      ? mix(palette.accent, under, tokens.state.hoverOnFill)
      : $mentioned
        ? mix(palette.accent, under, tokens.state.pressed)
        : 'transparent';
    return {
      ...reducedMotion,
      position: 'relative',
      display: 'flex',
      gap: `${tokens.space.md}px`,
      minWidth: 0,
      padding: `${$continued ? tokens.space['2xs'] : tokens.space.sm}px ${tokens.space.md}px ${tokens.space['2xs']}px`,
      borderRadius: `${tokens.radius.md}px`,
      background: rest,
      // The mention rail: an inset edge, so it takes no room and does not rest on the tint alone.
      boxShadow: $mentioned ? `inset ${tokens.border.selected}px 0 0 ${palette.accent}` : 'none',
      transition: `background-color ${tokens.motion.slow}ms`,
      outline: 'none',
      '&:focus-visible': focusRing(palette, -tokens.border.focus),
      // While a finger is held down: no iOS callout and no text selection under the actions Sheet. Only then, so
      // message text stays selectable with a mouse.
      '&[data-pressing]': { WebkitTouchCallout: 'none', WebkitUserSelect: 'none', userSelect: 'none' },
      '@media (hover: hover)': {
        '&:hover': { background: $highlighted || $mentioned ? rest : mix(palette.text, under, tokens.state.hover) },
      },
      // The quiet parts (a continued row's time, the actions) show on hover and while focus is in the row.
      '&:focus-within [data-reveal]': shown,
      '@media (hover: hover) and (pointer: fine)': { '&:hover [data-reveal]': shown },
      // A Menu or Popover opened from the toolbar is in a portal, outside the row: while it is open (its trigger is
      // aria-expanded) the toolbar stays, so closing it can return focus to the trigger.
      '&:has([data-toolbar] [aria-expanded="true"]) [data-reveal]': shown,
    };
  },
);

const Gutter = styled('div')({
  // Wide enough for the longest gutter time ("12:59 PM" at `text.small`) plus a little slack, so the
  // continued row's time never spills out of the row's hover background. The avatar is centred in the
  // same column on header rows, so both stay aligned.
  flex: `0 0 ${tokens.layout.messageGutter}px`,
  width: `${tokens.layout.messageGutter}px`,
  display: 'flex',
  justifyContent: 'center',
});

const AvatarButton = styled('button')(({ theme }) => ({
  display: 'inline-flex',
  margin: 0,
  padding: 0,
  border: 'none',
  background: 'none',
  borderRadius: `${tokens.radius.full}px`,
  cursor: 'pointer',
  height: 'fit-content',
  '&:focus-visible': focusRing(kitTheme(theme).palette),
}));

const GutterTime = styled('span')(({ theme }) => {
  const { palette } = kitTheme(theme);
  const type = tokens.text.small;
  return {
    ...hidden,
    // On the first line of body text.
    paddingTop: `${(tokens.text.body.line - type.line) / 2}px`,
    whiteSpace: 'nowrap',
    fontFamily: theme.typography.fontFamily,
    fontSize: `${type.size}px`,
    lineHeight: `${type.line}px`,
    color: palette.textSecondary,
  };
});

const Column = styled('div', { shouldForwardProp: transientProps })<{ $pending: boolean }>(({ $pending }) => ({
  flex: '1 1 auto',
  minWidth: 0,
  display: 'flex',
  flexDirection: 'column',
  alignItems: 'stretch',
  gap: `${tokens.space['2xs']}px`,
  ...($pending && { opacity: tokens.state.disabled }),
}));

const Header = styled('div')({
  display: 'flex',
  alignItems: 'baseline',
  gap: `${tokens.space.sm}px`,
  minWidth: 0,
});

const TagSlot = styled('span')({ display: 'inline-flex', flexShrink: 0 });

const nameStyle = (theme: Parameters<typeof kitTheme>[0]) => {
  const { palette } = kitTheme(theme);
  const type = tokens.text.name;
  return {
    display: 'block',
    minWidth: 0,
    flex: '0 1 auto',
    overflow: 'hidden',
    textOverflow: 'ellipsis',
    whiteSpace: 'nowrap' as const,
    margin: 0,
    padding: 0,
    border: 'none',
    background: 'none',
    textAlign: 'start' as const,
    color: palette.text,
    fontFamily: `'${type.family}', ${theme.typography.fontFamily}`,
    fontSize: `${type.size}px`,
    lineHeight: `${type.line}px`,
    fontWeight: type.weight,
  };
};

const Name = styled('span')(({ theme }) => nameStyle(theme));
const NameButton = styled('button')(({ theme }) => ({
  ...nameStyle(theme),
  cursor: 'pointer',
  borderRadius: `${tokens.radius.sm}px`,
  '@media (hover: hover)': { '&:hover': { textDecoration: 'underline' } },
  '&:focus-visible': focusRing(kitTheme(theme).palette, 0),
}));

const Meta = styled('span')(({ theme }) => {
  const { palette } = kitTheme(theme);
  const type = tokens.text.small;
  return {
    display: 'inline-flex',
    alignItems: 'center',
    gap: `${tokens.space.xs}px`,
    flexShrink: 0,
    whiteSpace: 'nowrap',
    fontFamily: theme.typography.fontFamily,
    fontSize: `${type.size}px`,
    lineHeight: `${type.line}px`,
    color: palette.textSecondary,
  };
});

const Failed = styled('div')({
  display: 'flex',
  flexWrap: 'wrap',
  alignItems: 'center',
  gap: `${tokens.space.sm}px`,
});

/** Why it was not sent: a server's reason can be long, so it wraps (the icon stays on its first line). */
const FailedReason = styled('span', { shouldForwardProp: transientProps })<{ $muted: boolean }>(({ theme, $muted }) => {
  const { palette } = kitTheme(theme);
  const type = tokens.text.small;
  return {
    display: 'inline-flex',
    alignItems: 'flex-start',
    gap: `${tokens.space.xs}px`,
    minWidth: 0,
    overflowWrap: 'anywhere',
    fontFamily: theme.typography.fontFamily,
    fontSize: `${type.size}px`,
    lineHeight: `${type.line}px`,
    color: $muted ? palette.textSecondary : palette.danger,
    '& > svg': { flexShrink: 0, marginTop: `${(type.line - tokens.icon.xs) / 2}px` },
  };
});

const Reactions = styled('div')({
  display: 'flex',
  flexWrap: 'wrap',
  gap: `${tokens.space.xs}px`,
  marginTop: `${tokens.space.xs}px`,
});

const Slot = styled('div')({ minWidth: 0 });

const Actions = styled('div')(({ theme }) => {
  const lounge = kitTheme(theme);
  const { palette } = lounge;
  return {
    ...hidden,
    position: 'absolute',
    top: `-${tokens.space.md}px`,
    insetInlineEnd: `${tokens.space.md}px`,
    zIndex: 1,
    display: 'flex',
    gap: `${tokens.space['2xs']}px`,
    padding: `${tokens.space['2xs']}px`,
    borderRadius: `${tokens.radius.full}px`,
    background: palette.surface,
    border: `${tokens.border.hairline}px solid ${palette.hairline}`,
    // A device that cannot hover never shows it: its actions come from a long press or the context-menu key.
    '@media (hover: none)': { display: 'none' },
  };
});

const Hidden = styled('span')({ ...visuallyHidden });

/**
 * One message in a compact list (principles §4): the author's avatar, name and time on one line, the words under
 * it, no bubble. Slots for a quote, attachments, reactions and a thread footer. A `continued` row is a follow-on
 * from the same author. The row is one stop of the list's roving focus; its actions open on long press,
 * right-click or the context-menu key, or show as a toolbar on hover and focus.
 */
export function MessageRow({
  author,
  tag,
  authorColour,
  avatarSrc,
  avatarColour,
  time,
  dateTime,
  timeLabel,
  continued = false,
  mentioned = false,
  highlighted = false,
  state = 'sent',
  failedReason,
  retrying = false,
  edited = false,
  pinned = false,
  quote,
  body,
  attachments,
  reactions,
  footer,
  actions,
  onOpenActions,
  onOpenAuthor,
  onRetry,
  retryLabel = 'Retry',
  failedActions,
  retryVariant = 'text',
  failedTone = 'danger',
  onDelete,
  focus,
  ref,
  id,
}: MessageRowProps): JSX.Element {
  const on = useSurface();
  const uid = useId();
  const authorId = `${uid}-author`;
  const tinted = mentioned || highlighted;
  const nameColour = authorColour && !tinted ? { color: authorColour } : undefined;
  const timeId = `${uid}-time`;
  const tagId = `${uid}-tag`;
  // The running long press: its timer, where it started and the row it marks as pressed.
  const press = useRef<{ timer: ReturnType<typeof setTimeout>; x: number; y: number; row: HTMLElement } | null>(null);
  // A long press fired: the context menu (Android) and the click (iOS) that follow it are its, not new presses.
  const firedRef = useRef(false);
  // The pointer that last went down on the row, until its context menu (or its release) uses it up. A context menu
  // with none came from the keyboard or a screen reader.
  const pointerRef = useRef<{ touch: boolean; nested: boolean } | null>(null);
  // When the keyboard last asked (the context-menu key, Shift+F10), to drop the context menu the browser may add.
  const keyAskedAt = useRef<number | null>(null);
  // Ends the ghost-click window after a fired long press is released.
  const ghostTimer = useRef<ReturnType<typeof setTimeout> | null>(null);
  // Focus is somewhere in the row: its controls are Tab stops (rowTabScope).
  const [focusWithin, setFocusWithin] = useState(false);
  const endGhostWindow = () => {
    if (ghostTimer.current !== null) clearTimeout(ghostTimer.current);
    ghostTimer.current = null;
  };

  const endPressing = (row: HTMLElement | null) => {
    if (row !== null) delete row.dataset.pressing;
  };
  const cancelPress = () => {
    if (press.current !== null) clearTimeout(press.current.timer);
    press.current = null;
  };
  useEffect(
    () => () => {
      cancelPress();
      endGhostWindow();
    },
    [],
  );
  // Events from a Menu, Popover or picker opened from a slot bubble here through React's tree, from outside the
  // row's DOM: they are not the row's (as listFocus).
  const fromRow = (event: { currentTarget: HTMLElement; target: EventTarget }) =>
    event.currentTarget.contains(event.target as Node);

  const onPointerDown = (event: PointerEvent<HTMLDivElement>) => {
    if (!fromRow(event)) return;
    endGhostWindow();
    firedRef.current = false;
    keyAskedAt.current = null;
    const row = event.currentTarget;
    const touch = event.pointerType === 'touch';
    const nested = within(event.target, row, NESTED_CONTROL);
    pointerRef.current = { touch, nested };
    if (onOpenActions === undefined || !touch || nested) return;
    cancelPress();
    const x = event.clientX;
    const y = event.clientY;
    const timer = setTimeout(() => {
      press.current = null;
      firedRef.current = true;
      onOpenActions({ via: 'touch', x, y });
    }, LONG_PRESS_MS);
    press.current = { timer, x, y, row };
    row.dataset.pressing = '';
  };
  const onPointerMove = (event: PointerEvent<HTMLDivElement>) => {
    if (!fromRow(event)) return;
    const start = press.current;
    if (start === null) return;
    if (Math.hypot(event.clientX - start.x, event.clientY - start.y) > LONG_PRESS_SLOP) {
      cancelPress();
      endPressing(event.currentTarget);
    }
  };
  const onPointerEnd = (event: PointerEvent<HTMLDivElement>) => {
    if (!fromRow(event)) return;
    cancelPress();
    endPressing(event.currentTarget);
    if (firedRef.current) {
      endGhostWindow();
      ghostTimer.current = setTimeout(() => {
        ghostTimer.current = null;
        firedRef.current = false;
      }, GHOST_CLICK_MS);
    }
    // Windows raises a right-click's context menu after the button comes up: keep that pointer for it.
    if (event.type === 'pointerup' && !(event.pointerType === 'mouse' && event.button === 2)) pointerRef.current = null;
  };
  const onClickCapture = (event: MouseEvent<HTMLDivElement>) => {
    // The click a fired long press leaves behind (iOS): it must not also press the reaction or link under the finger.
    if (!firedRef.current || !fromRow(event)) return;
    firedRef.current = false;
    endGhostWindow();
    event.preventDefault();
    event.stopPropagation();
  };
  const onContextMenu = (event: MouseEvent<HTMLDivElement>) => {
    if (onOpenActions === undefined || !fromRow(event)) return;
    const row = event.currentTarget;
    const pointer = pointerRef.current;
    pointerRef.current = null;
    // A field's own menu (paste, select) stays.
    if (within(event.target, row, EDITABLE)) return;
    // A touch long press also raises a context menu (Android): the timer already handled it, or does now.
    if (press.current !== null) {
      const { x, y } = press.current;
      cancelPress();
      firedRef.current = true;
      event.preventDefault();
      onOpenActions({ via: 'touch', x, y });
      return;
    }
    if (firedRef.current) {
      event.preventDefault();
      return;
    }
    // A pointer went down on the row first, and the browser (when it says) agrees it was a pointer. Otherwise the
    // keyboard or a screen reader asked, and the coordinates are not a real point.
    const pointerType = (event.nativeEvent as { pointerType?: unknown }).pointerType;
    if (pointer === null || pointerType === '') {
      event.preventDefault();
      const asked = keyAskedAt.current;
      keyAskedAt.current = null;
      // The keydown already opened them; this is the browser's echo of the same key.
      if (asked !== null && event.timeStamp - asked < KEY_ECHO_MS) return;
      onOpenActions({ via: 'keyboard' });
      return;
    }
    // A long press on a link or a button inside the row: the browser's own menu (copy the link).
    if (pointer.touch && pointer.nested) return;
    event.preventDefault();
    onOpenActions({ via: pointer.touch ? 'touch' : 'pointer', x: event.clientX, y: event.clientY });
  };
  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    pointerRef.current = null;
    const asked =
      event.key === 'ContextMenu' ||
      (event.key === 'F10' && event.shiftKey) ||
      // Enter on the focused row: a keyboard that cannot hover has no toolbar, so this is its way to the actions.
      (event.key === 'Enter' && !event.shiftKey && !event.altKey && !event.ctrlKey && !event.metaKey && !event.repeat);
    // Only the row itself: a key on a control inside it (a reaction, a link) is that control's.
    if (asked && onOpenActions !== undefined && event.target === event.currentTarget) {
      event.preventDefault();
      if (event.key !== 'Enter') keyAskedAt.current = event.timeStamp;
      onOpenActions({ via: 'keyboard' });
      return;
    }
    // A field in the row (the inline editor) owns its keys: arrows, Home, End and Escape move its caret or cancel the
    // edit, never the list's focus.
    if (within(event.target, event.currentTarget, EDITABLE)) return;
    focus?.onKeyDown?.(event);
  };

  const onFocusCapture = () => setFocusWithin(true);
  const onBlurCapture = (event: FocusEvent<HTMLDivElement>) => {
    const next = event.relatedTarget;
    if (!(next instanceof Node) || !event.currentTarget.contains(next)) setFocusWithin(false);
  };
  // Without `focus` the row is not in a roving list: its controls keep their natural Tab stops.
  const tabActive = focus === undefined || focus.tabStop || focusWithin;

  const pending = state === 'pending';
  const failed = state === 'failed';
  const timeElement = (
    <time id={timeId} dateTime={dateTime} title={timeLabel}>
      {time}
      {timeLabel !== undefined && <Hidden>, {timeLabel}</Hidden>}
    </time>
  );
  const marks = (
    <>
      {edited && <Meta>(edited)</Meta>}
      {pinned && (
        <Meta>
          <Icon name="Pin" size="xs" tip="Pinned" />
          <Hidden>Pinned</Hidden>
        </Meta>
      )}
      {pending && <Meta>Sending…</Meta>}
    </>
  );

  return (
    <Root
      ref={ref}
      id={id}
      role="article"
      aria-labelledby={tag === undefined ? `${authorId} ${timeId}` : `${authorId} ${tagId} ${timeId}`}
      aria-busy={pending || undefined}
      tabIndex={focus === undefined ? undefined : focus.tabStop ? 0 : -1}
      // The list core's roving focus moves focus to the element carrying this attribute.
      data-row-focus-target={focus === undefined ? undefined : 'true'}
      onFocus={focus?.onFocus}
      onFocusCapture={focus === undefined ? undefined : onFocusCapture}
      onBlurCapture={focus === undefined ? undefined : onBlurCapture}
      onKeyDown={onKeyDown}
      onPointerDown={onPointerDown}
      onPointerMove={onPointerMove}
      onPointerUp={onPointerEnd}
      onPointerCancel={onPointerEnd}
      onClickCapture={onClickCapture}
      onContextMenu={onContextMenu}
      $continued={continued}
      $mentioned={mentioned}
      $highlighted={highlighted}
      $on={on}
    >
      <RowTabScopeContext value={tabActive}>
      <Gutter>
        {continued ? (
          <GutterTime data-reveal="" aria-hidden="true">
            {time}
          </GutterTime>
        ) : onOpenAuthor !== undefined ? (
          // The name is the keyboard path to the profile; the avatar is a pointer shortcut to the same place.
          <AvatarButton type="button" tabIndex={-1} aria-hidden="true" onClick={onOpenAuthor}>
            <Avatar decorative name={author} src={avatarSrc} colour={avatarColour} size="md" />
          </AvatarButton>
        ) : (
          <Avatar decorative name={author} src={avatarSrc} colour={avatarColour} size="md" />
        )}
      </Gutter>
      <Column $pending={pending}>
        {continued ? (
          <Hidden>
            <span id={authorId}>{author}</span> {tag !== undefined && <span id={tagId}>{tag}</span>} {timeElement}
          </Hidden>
        ) : (
          <Header>
            {onOpenAuthor !== undefined ? (
              <NameButton id={authorId} type="button" dir="auto" style={nameColour} onClick={onOpenAuthor} tabIndex={tabActive ? undefined : -1}>
                {author}
              </NameButton>
            ) : (
              <Name id={authorId} dir="auto" style={nameColour}>
                {author}
              </Name>
            )}
            {tag !== undefined && (
              <TagSlot id={tagId}>
                <Pill size="sm">{tag}</Pill>
              </TagSlot>
            )}
            <Meta>{timeElement}</Meta>
            {marks}
          </Header>
        )}
        {continued && (edited || pinned || pending) && <Header>{marks}</Header>}
        {quote !== undefined && (
          <RowTintedContext value={tinted}>
            <Slot>{quote}</Slot>
          </RowTintedContext>
        )}
        {body !== undefined && <Slot>{body}</Slot>}
        {attachments !== undefined && <Slot>{attachments}</Slot>}
        {failed && (
          <Failed>
            <FailedReason $muted={failedTone === 'muted'}>
              {failedTone === 'danger' && <Icon name="CircleAlert" size="xs" tone="danger" />}
              <span>{failedReason ?? 'Not sent'}</span>
            </FailedReason>
            {onRetry !== undefined && (
              <Button variant={retryVariant} size="sm" loading={retrying} onClick={onRetry}>
                {retryLabel}
              </Button>
            )}
            {failedActions}
            {onDelete !== undefined && (
              <Button variant="quietDanger" size="sm" onClick={onDelete}>
                Delete
              </Button>
            )}
          </Failed>
        )}
        {reactions !== undefined && <Reactions>{reactions}</Reactions>}
        {footer !== undefined && <Slot>{footer}</Slot>}
      </Column>
      {actions !== undefined && (
        <Actions data-reveal="" data-toolbar="" role="toolbar" aria-label={`Actions for ${author}'s message`}>
          <SurfaceContext value="surface">{actions}</SurfaceContext>
        </Actions>
      )}
      </RowTabScopeContext>
    </Root>
  );
}
