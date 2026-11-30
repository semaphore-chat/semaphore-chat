/**
 * A small panel on the voice stage, for a row of actions or a picker: the kit Sheet on a phone or a touch-first
 * device (where a floating panel's target is under a thumb), the kit Popover otherwise, anchored beside the control
 * that opened it or at a point.
 *
 * The decision is the chat's (`ChannelChat` / `MessageActionsSheet`): a touch-first layout gets the Sheet, and a
 * phone is always one. The Popover keeps its opener for focus; the Sheet's title names it, and its Close, Escape and
 * scrim close it.
 */
import type { JSX, ReactNode } from 'react';
import { Popover, Sheet, useWidthRange } from '../../../../kit';
import { useTouchFirst } from '../../../../data/touchFirst';

export interface RoomOverlayProps {
  open: boolean;
  /** The control the panel opens from; focus returns to it when it closes. */
  anchor: HTMLElement | null;
  /** Open at this viewport point instead of beside `anchor` (a right-click at the cursor). */
  point?: { x: number; y: number };
  /** Names the panel for assistive technology; the Sheet also shows it. */
  title: string;
  onClose(): void;
  children: ReactNode;
}

export function RoomOverlay({ open, anchor, point, title, onClose, children }: RoomOverlayProps): JSX.Element {
  const range = useWidthRange();
  const touchFirst = useTouchFirst(range);
  if (range === 'phone' || touchFirst) {
    return (
      <Sheet open={open} onClose={() => onClose()} title={title}>
        {children}
      </Sheet>
    );
  }
  return (
    <Popover open={open} anchor={anchor} point={point} onClose={onClose} label={title} placement="top-start">
      {children}
    </Popover>
  );
}
