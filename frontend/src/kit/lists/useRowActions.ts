/**
 * How a ListRow is asked for its own actions: a right-click, a touch long press, the context-menu key or Shift+F10.
 * (MessageRow has its own, which also answers Enter; a row here is a link or a button, whose Enter is its own.)
 */
import { useEffect, useRef, type KeyboardEvent, type MouseEvent, type PointerEvent } from 'react';
import { GHOST_CLICK_MS, KEY_ECHO_MS, LONG_PRESS_MS, LONG_PRESS_SLOP, NESTED_CONTROL, within } from '../behaviour/press';
import type { OpenActionsRequest } from '../chat/MessageRow';

/**
 * How the actions were asked for, with the point for a pointer or a finger (where a Menu opens), and the row's own
 * link or button (where a Menu opens for the keyboard, and where focus returns).
 */
export type RowActionsRequest = OpenActionsRequest & { anchor: HTMLElement };

interface Options {
  onOpenActions: ((request: RowActionsRequest) => void) | undefined;
  /** The row's link or button. A long press on any other control in the row is that control's. */
  main: { current: HTMLElement | null };
}

export function useRowActions({ onOpenActions, main }: Options) {
  const press = useRef<{ timer: ReturnType<typeof setTimeout>; x: number; y: number } | null>(null);
  // A long press fired: the context menu (Android) and the click (iOS) that follow it are its, not new presses.
  const fired = useRef(false);
  // The pointer that last went down on the row. A context menu with none came from the keyboard or a screen reader.
  const pointer = useRef<{ touch: boolean; nested: boolean } | null>(null);
  const keyAskedAt = useRef<number | null>(null);
  const ghost = useRef<ReturnType<typeof setTimeout> | null>(null);

  const cancelPress = () => {
    if (press.current !== null) clearTimeout(press.current.timer);
    press.current = null;
  };
  const endGhost = () => {
    if (ghost.current !== null) clearTimeout(ghost.current);
    ghost.current = null;
  };
  useEffect(
    () => () => {
      cancelPress();
      endGhost();
    },
    [],
  );

  if (onOpenActions === undefined) return undefined;

  // Events from a layer opened from a slot bubble here through React's tree, from outside the row's DOM.
  const fromRow = (event: { currentTarget: HTMLElement; target: EventTarget }) =>
    event.currentTarget.contains(event.target as Node);
  const ask = (request: OpenActionsRequest, row: HTMLElement) => onOpenActions({ ...request, anchor: main.current ?? row });

  const onPointerEnd = (event: PointerEvent<HTMLElement>) => {
    if (!fromRow(event)) return;
    cancelPress();
    if (fired.current) {
      endGhost();
      ghost.current = setTimeout(() => {
        ghost.current = null;
        fired.current = false;
      }, GHOST_CLICK_MS);
    }
    // Windows raises a right-click's context menu after the button comes up: keep that pointer for it.
    if (event.type === 'pointerup' && !(event.pointerType === 'mouse' && event.button === 2)) pointer.current = null;
  };

  return {
    onPointerDown(event: PointerEvent<HTMLElement>) {
      if (!fromRow(event)) return;
      endGhost();
      fired.current = false;
      keyAskedAt.current = null;
      const touch = event.pointerType === 'touch';
      const row = event.currentTarget;
      // The row's own link or button is not "nested": a press there is the row's.
      const nested = within(event.target, row, NESTED_CONTROL) && !main.current?.contains(event.target as Node);
      pointer.current = { touch, nested };
      cancelPress();
      if (!touch || nested) return;
      const x = event.clientX;
      const y = event.clientY;
      const timer = setTimeout(() => {
        press.current = null;
        fired.current = true;
        ask({ via: 'touch', x, y }, row);
      }, LONG_PRESS_MS);
      press.current = { timer, x, y };
    },
    onPointerMove(event: PointerEvent<HTMLElement>) {
      const start = press.current;
      if (start !== null && Math.hypot(event.clientX - start.x, event.clientY - start.y) > LONG_PRESS_SLOP) cancelPress();
    },
    onPointerUp: onPointerEnd,
    onPointerCancel: onPointerEnd,
    onClickCapture(event: MouseEvent<HTMLElement>) {
      // The click a fired long press leaves behind: it must not also open the row.
      if (!fired.current || !fromRow(event)) return;
      fired.current = false;
      endGhost();
      event.preventDefault();
      event.stopPropagation();
    },
    onContextMenu(event: MouseEvent<HTMLElement>) {
      if (!fromRow(event)) return;
      const row = event.currentTarget;
      const down = pointer.current;
      pointer.current = null;
      // A long press on a nested control (Android) is that control's, as in MessageRow.
      if (down?.touch && down.nested) return;
      event.preventDefault();
      // A touch long press also raises a context menu (Android): the timer already handled it, or does now.
      if (press.current !== null) {
        const { x, y } = press.current;
        cancelPress();
        fired.current = true;
        ask({ via: 'touch', x, y }, row);
        return;
      }
      if (fired.current) return;
      const pointerType = (event.nativeEvent as { pointerType?: unknown }).pointerType;
      if (down === null || pointerType === '') {
        const asked = keyAskedAt.current;
        keyAskedAt.current = null;
        // The keydown already opened them; this is the browser's echo of the same key.
        if (asked !== null && event.timeStamp - asked < KEY_ECHO_MS) return;
        ask({ via: 'keyboard' }, row);
        return;
      }
      ask({ via: down.touch ? 'touch' : 'pointer', x: event.clientX, y: event.clientY }, row);
    },
    onKeyDown(event: KeyboardEvent<HTMLElement>) {
      if (!fromRow(event)) return;
      pointer.current = null;
      if (event.key !== 'ContextMenu' && !(event.key === 'F10' && event.shiftKey)) return;
      event.preventDefault();
      keyAskedAt.current = event.timeStamp;
      ask({ via: 'keyboard' }, event.currentTarget);
    },
  };
}
