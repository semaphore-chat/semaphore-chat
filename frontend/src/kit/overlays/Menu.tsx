import { useRef, useState, type JSX, type KeyboardEvent, type MouseEvent } from 'react';
import { createPortal } from 'react-dom';
import MuiMenu from '@mui/material/Menu';
import MenuItem from '@mui/material/MenuItem';
import { styled, type Theme } from '@mui/material/styles';
import { tokens } from '../../theme/generated/tokens';
import { LiveRegionSlot } from '../behaviour/hosts/LiveRegionSlot';
import { useOverlayLayer } from '../behaviour/hosts/overlay';
import { Icon } from '../display/Icon';
import { KeyCap } from '../display/KeyCap';
import type { IconName } from '../icons/generated';
import { kitTheme } from '../theme/KitProvider';
import { mix } from '../theme/mix';
import { focusRing, interactiveStates } from '../theme/states';
import { SurfaceContext } from '../theme/onSurface';
import { transientProps } from '../theme/transientProps';
import { useOverlayContainer } from './overlayContainer';
import {
  ANCHOR_GAP,
  fadeTransition,
  menuItemStyle,
  overlaySurface,
  placementOrigins,
  reducedMotion,
  type Placement,
} from './surface';

export type MenuEntry =
  | {
      id: string;
      label: string;
      icon?: IconName;
      /** Keys shown at the right, one KeyCap each: `['Shift', 'D']`. */
      shortcut?: string[];
      tone?: 'default' | 'danger';
      disabled?: boolean;
      /**
       * One choice of a set (a notification level): the item is a `menuitemradio`, checked or not, with a check mark
       * at the right when it is.
       */
      checked?: boolean;
      onSelect: () => void;
    }
  | { id: string; divider: true }
  | {
      id: string;
      /** Names the group of items ("Quick reactions"). */
      label: string;
      /** A line of small square items side by side, one stop in the Up and Down order. */
      row: MenuRowItem[];
    };

/** One square item of a row. */
export interface MenuRowItem {
  id: string;
  /** What is drawn: an emoji. */
  glyph: string;
  /** Its accessible name ("React with thumbs up"). */
  label: string;
  /** Given (either way), the item is a toggle: a `menuitemcheckbox`, on with an accent border and tint. */
  selected?: boolean;
  disabled?: boolean;
  onSelect: () => void;
}

export interface MenuProps {
  open: boolean;
  /** The element the menu opens from; focus returns to whatever had it when the menu opened. */
  anchor: HTMLElement | null;
  /**
   * Opens at this point instead of beside `anchor` (a right-click: the cursor, in viewport coordinates). `anchor` is
   * still the menu's opener for focus.
   */
  point?: { x: number; y: number };
  onClose: () => void;
  /** Names the menu for assistive technology. */
  label: string;
  items: MenuEntry[];
  placement?: Placement;
}

const Item = styled(MenuItem, {
  shouldForwardProp: transientProps,
})<{ $danger: boolean }>(({ theme, $danger }) => {
  const { palette } = kitTheme(theme);
  return {
    ...menuItemStyle(kitTheme(theme)),
    ...($danger && { color: palette.danger }),
    '& > .icon': {
      display: 'inline-flex',
      color: $danger ? palette.danger : palette.textSecondary,
    },
  };
});

const Keys = styled('span')({
  display: 'inline-flex',
  alignItems: 'center',
  gap: `${tokens.space['2xs']}px`,
  marginLeft: `${tokens.space.lg}px`,
});

const Line = styled('li')(({ theme }) => ({
  listStyle: 'none',
  height: `${tokens.border.hairline}px`,
  margin: `${tokens.space.xs}px 0`,
  background: kitTheme(theme).palette.hairline,
}));

/** MUI's MenuList gives focus to its first child that does not set this flag; a divider must never get it. */
function Divider(): JSX.Element {
  return <Line role="separator" />;
}
Divider.muiSkipListHighlight = true;

const RowRoot = styled('li')({
  display: 'flex',
  gap: `${tokens.space['2xs']}px`,
  listStyle: 'none',
  outline: 'none',
});

const Square = styled('button', { shouldForwardProp: transientProps })<{ $on: boolean }>(({ theme, $on }) => {
  const { palette } = kitTheme(theme);
  const tint = $on ? mix(palette.accent, palette.surface, tokens.state.hoverOnFill) : palette.surface;
  return {
    boxSizing: 'border-box',
    display: 'inline-flex',
    alignItems: 'center',
    justifyContent: 'center',
    flexShrink: 0,
    width: `${tokens.control.sm}px`,
    height: `${tokens.control.sm}px`,
    padding: 0,
    border: `${tokens.border.selected}px solid ${$on ? palette.accent : 'transparent'}`,
    borderRadius: `${tokens.radius.md}px`,
    background: tint,
    color: palette.text,
    fontSize: `${tokens.icon.lg}px`,
    lineHeight: 1,
    cursor: 'pointer',
    ...interactiveStates({ palette, under: tint, hover: tokens.state.hover, pressed: tokens.state.pressed }),
    '&:focus-visible': focusRing(palette, -tokens.border.focus),
    '&:disabled': { opacity: tokens.state.disabled, cursor: 'default' },
    // Items are side by side, so a finger's target is the square itself.
    '@media (pointer: coarse)': {
      width: `${tokens.layout.touchTarget}px`,
      height: `${tokens.layout.touchTarget}px`,
    },
  };
});

interface RowProps {
  label: string;
  items: MenuRowItem[];
  onPick: (item: MenuRowItem) => void;
  /** MUI's MenuList reads it: a row with nothing to choose is not a stop. */
  disabled: boolean;
}

/**
 * A row entry. MUI's MenuList moves focus between its direct children, so the row is one of them (focusable, to be
 * found) and hands focus on to one of its items. Left and Right move among them, wrapping and skipping the disabled.
 */
function Row({ label, items, onPick, disabled }: RowProps): JSX.Element {
  const root = useRef<HTMLLIElement>(null);
  const current = useRef(0);
  // Set while the row takes focus itself, to hand Up and Down to the MenuList.
  const leaving = useRef(false);
  const buttons = () => Array.from(root.current?.querySelectorAll('button') ?? []);
  const enter = () => {
    const all = buttons();
    const last = all[current.current];
    (last !== undefined && !last.disabled ? last : all.find((button) => !button.disabled))?.focus();
  };
  const onKeyDown = (event: KeyboardEvent<HTMLLIElement>) => {
    if (event.key === 'ArrowUp' || event.key === 'ArrowDown') {
      // The MenuList finds its next child from the focused one, so that must be the row.
      leaving.current = true;
      root.current?.focus();
      leaving.current = false;
      // A menu of this row alone comes back to it: then the item takes focus again.
      queueMicrotask(() => {
        if (document.activeElement === root.current) enter();
      });
      return;
    }
    const step = event.key === 'ArrowRight' ? 1 : event.key === 'ArrowLeft' ? -1 : 0;
    if (step === 0) {
      // Enter and Space are the button's own.
      if (event.key === 'Enter' || event.key === ' ') event.stopPropagation();
      return;
    }
    event.preventDefault();
    event.stopPropagation();
    const enabled = buttons().filter((button) => !button.disabled);
    const at = enabled.indexOf(document.activeElement as HTMLButtonElement);
    enabled[(at + step + enabled.length) % enabled.length]?.focus();
  };

  return (
    <RowRoot
      ref={root}
      role="group"
      aria-label={label}
      tabIndex={disabled ? undefined : -1}
      onKeyDown={onKeyDown}
      onFocus={(event) => {
        if (event.target === event.currentTarget) {
          if (!leaving.current) enter();
          return;
        }
        current.current = buttons().indexOf(event.target as EventTarget as HTMLButtonElement);
      }}
    >
      {items.map((item) => (
        <Square
          key={item.id}
          type="button"
          role={item.selected === undefined ? 'menuitem' : 'menuitemcheckbox'}
          aria-checked={item.selected}
          aria-label={item.label}
          tabIndex={-1}
          disabled={item.disabled}
          $on={item.selected === true}
          onClick={() => onPick(item)}
        >
          {item.glyph}
        </Square>
      ))}
    </RowRoot>
  );
}

/** A menu never opens with focus in a row: its items act at once, and a stray Enter must not choose one. */
Row.muiSkipListHighlight = true;

/** A held key chooses nothing: the Enter that opened the menu goes on repeating on whatever now has focus. */
function ignoreRepeat(event: KeyboardEvent<HTMLElement>): void {
  if (event.repeat && (event.key === 'Enter' || event.key === ' ')) {
    event.preventDefault();
    event.stopPropagation();
  }
}

const paperSx = (theme: Theme) => ({
  ...overlaySurface(kitTheme(theme)),
  ...reducedMotion,
});

const listSx = { padding: `${tokens.space.xs}px` };

/**
 * A menu of actions that opens from an `anchor`, a layer of the overlay stack.
 * The stack decides when it closes (Escape, a press outside, Tab) and where
 * focus goes after (back to whatever had it when the menu opened). MUI's Menu
 * draws it, keeps the press outside from reaching the page (its invisible
 * backdrop), and supplies the list keys: focus moves to the first item that is
 * not a row (a row above it is one Up away), the arrows, Home, End and typing a letter move it, a disabled item is skipped.
 * Choosing an item calls `onSelect`, then `onClose`.
 */
export function Menu({ open, anchor, point, onClose, label, items, placement = 'bottom-start' }: MenuProps): JSX.Element {
  const { anchorOrigin, transformOrigin } = placementOrigins(placement);
  const gap = placement.startsWith('bottom') ? ANCHOR_GAP : -ANCHOR_GAP;
  // Inside a Dialog the menu renders in the Dialog, where its focus trap lets focus in.
  const container = useOverlayContainer();
  // The menu's modal root: its live-region slot goes there, outside the list MUI manages.
  const [modalRoot, setModalRoot] = useState<HTMLElement | null>(null);
  const paper = useRef<HTMLDivElement>(null);
  const { forcedClosed } = useOverlayLayer({
    kind: 'menu',
    open,
    panel: paper,
    // Safari does not focus a clicked button: then focus returns to the anchor.
    fallbackOpener: anchor,
    onRequestClose: () => onClose(),
  });
  const shown = open && !forcedClosed;
  // With no ordinary item to start on, focus goes to the menu itself: the arrows lead into it.
  const noStart = items.every((entry) => 'row' in entry || 'divider' in entry || entry.disabled === true);
  return (
    // A portal: reset to the menu's own layer, whatever it was opened from.
    <SurfaceContext value="surface">
    <MuiMenu
      open={shown}
      anchorEl={point === undefined ? anchor : undefined}
      anchorReference={point === undefined ? 'anchorEl' : 'anchorPosition'}
      anchorPosition={point === undefined ? undefined : { top: point.y, left: point.x }}
      container={container}
      // No onClose: MUI's reasons (escapeKeyDown, backdropClick, tabKeyDown) are not ours to act on.
      disableEscapeKeyDown
      disableRestoreFocus
      anchorOrigin={anchorOrigin}
      transformOrigin={transformOrigin}
      marginThreshold={tokens.layout.gutter}
      transitionDuration={tokens.motion.fast}
      {...fadeTransition}
      slotProps={{
        root: {
          ref: setModalRoot,
          onContextMenu: (event: MouseEvent<HTMLElement>) => {
            const inMenu = paper.current?.contains(event.target as Node) ?? false;
            // Opened without a point (the keyboard): the context-menu key's own event can follow on key-up, on the
            // item that now has focus (Windows Chromium). The browser's menu must not open over ours.
            if (point === undefined) {
              if (inMenu) event.preventDefault();
              return;
            }
            // A right-click away from a cursor menu closes it, as a press outside does, and the browser's menu stays hidden.
            if (inMenu) return;
            event.preventDefault();
            onClose();
          },
        },
        paper: { sx: [paperSx, { marginTop: `${point === undefined ? gap : 0}px` }], ref: paper },
        list: {
          'aria-label': label,
          sx: listSx,
          onKeyDownCapture: ignoreRepeat,
          ...(noStart && { autoFocus: true }),
        },
      }}
    >
      {items
        .filter((entry) => !('row' in entry) || entry.row.length > 0)
        .map((entry) => {
        if ('row' in entry) {
          return (
            <Row
              key={entry.id}
              label={entry.label}
              items={entry.row}
              disabled={entry.row.every((item) => item.disabled)}
              onPick={(item) => {
                item.onSelect();
                onClose();
              }}
            />
          );
        }
        if ('divider' in entry) {
          return <Divider key={entry.id} />;
        }
        const danger = entry.tone === 'danger';
        return (
          <Item
            key={entry.id}
            $danger={danger}
            disabled={entry.disabled}
            {...(entry.checked !== undefined && { role: 'menuitemradio', 'aria-checked': entry.checked })}
            // MUI relies on CSS pointer-events to keep a disabled item from
            // being chosen; an assistive technology's synthetic click skips CSS.
            onClick={() => {
              if (entry.disabled) {
                return;
              }
              entry.onSelect();
              onClose();
            }}
          >
            {entry.icon !== undefined && (
              <span className="icon">
                <Icon name={entry.icon} size="md" />
              </span>
            )}
            <span className="label">{entry.label}</span>
            {entry.checked === true && (
              <Keys>
                <Icon name="Check" size="md" />
              </Keys>
            )}
            {entry.shortcut !== undefined && (
              <Keys>
                {entry.shortcut.map((key) => (
                  <KeyCap key={key}>{key}</KeyCap>
                ))}
              </Keys>
            )}
          </Item>
        );
      })}
    </MuiMenu>
    {modalRoot !== null && createPortal(<LiveRegionSlot scope="layer" active={shown} />, modalRoot)}
    </SurfaceContext>
  );
}
