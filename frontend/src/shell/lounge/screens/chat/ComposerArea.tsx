/**
 * The composer of a DM and what stands in its place (#1576). The composer stays mounted under a box, hidden and
 * inert, so what it holds (the files in its tray) is kept. The box's title is announced, and the focus follows:
 * from the composer to the box (not to a button, which a key being typed could press), and back after a choice.
 */
import { useEffect, useLayoutEffect, useRef, type JSX, type ReactNode, type RefObject } from 'react';
import { useAnnounce } from '../../../../kit';

export function ComposerArea({
  title,
  box,
  inputRef,
  children,
}: {
  /** What the box says; null: there is no box. */
  title: string | null;
  box: ReactNode;
  inputRef: RefObject<HTMLTextAreaElement | null>;
  children: ReactNode;
}): JSX.Element {
  const area = useRef<HTMLDivElement>(null);
  const boxed = title !== null;
  const holder = useRef<HTMLDivElement>(null);
  const announce = useAnnounce();
  useEffect(() => {
    if (title !== null) announce(title);
  }, [title, announce]);
  const shown = useRef(title);
  /** Whether the focus was here as the box was about to change: read while the old one is still on the screen. */
  const had = useRef(false);
  if (shown.current !== title) had.current = !!area.current?.contains(document.activeElement);
  useLayoutEffect(() => {
    if (shown.current === title) return;
    shown.current = title;
    if (!had.current) return;
    if (boxed) holder.current?.focus({ preventScroll: true });
    else inputRef.current?.focus({ preventScroll: true });
  }, [title, boxed, inputRef]);
  return (
    <div ref={area} style={{ display: 'contents' }}>
      {boxed && (
        <div ref={holder} tabIndex={-1} style={{ outline: 'none' }}>
          {box}
        </div>
      )}
      <div hidden={boxed} inert={boxed} style={boxed ? undefined : { display: 'contents' }}>
        {children}
      </div>
    </div>
  );
}
