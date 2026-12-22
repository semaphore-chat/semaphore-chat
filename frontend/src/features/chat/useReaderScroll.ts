/**
 * MessageListCore's scrolls to a row, and the reader's own scrolling, which wins over them.
 *
 * Going to a row takes several steps: a second-frame re-assert, and virtua, which scrolls to the row again whenever a
 * row is measured, until 150 ms pass without one. Neither looks at the reader, so one who starts to scroll in between
 * was thrown back. The reader's input ends such a scroll. If it turns out not to have taken them anywhere (a pixel of
 * jitter, a finger that barely moved), the list finishes going there once the input stops, so it keeps following.
 *
 * virtua has no call that says it is still going, so this mirrors its rule: under way until 150 ms after our call or
 * the last measurement since (`noteMeasured`, fed by the list's ResizeObservers). `onScrollEnd` would not do: it is
 * debounced on scroll events, not on the measurements that keep virtua at it. With nothing under way the input calls
 * nothing: a scroll of ours would switch off virtua's holding back of corrections while an iOS reader scrolls.
 */
import { useCallback, useEffect, useRef, type RefObject } from "react";
import type { VListHandle } from "virtua";

/** virtua's: a scroll to a row ends this long after the last measurement. */
const SCROLL_UNDER_WAY_MS = 150;
/** The reader's input and their scrolling have stopped after this long without either. */
const QUIET_MS = 150;
/** Wheel turns that add up to less have not taken the reader away (the list's pin threshold). */
const WHEEL_AWAY_PX = 40;
/** A finger that moved less has not scrolled: browsers wait about this long before they do. */
const TOUCH_AWAY_PX = 10;
const WHEEL_LINE_PX = 16;

type Align = "start" | "center" | "end" | "nearest";
type Target = { id: string | undefined; index: number; align: Align; newest: boolean };

/** A scroller between `target` and `scroller` takes this turn or drag, so the list does not move. */
function takenInside(target: EventTarget | null, scroller: HTMLElement | null, down: boolean): boolean {
  for (let el = target instanceof Element ? target : null; el && el !== scroller; el = el.parentElement) {
    const room = down ? el.scrollHeight - el.clientHeight - el.scrollTop >= 1 : el.scrollTop > 0;
    if (room && el.scrollHeight > el.clientHeight && /auto|scroll/.test(getComputedStyle(el).overflowY)) return true;
  }
  return false;
}

export function useReaderScroll(
  vlistRef: RefObject<VListHandle | null>,
  listContainerRef: RefObject<HTMLDivElement | null>,
  messagesRef: RefObject<readonly { id: string }[]>,
  pinnedRef: RefObject<boolean>,
) {
  /** Goes up with each scroll input of the reader; a later step runs only if it is still what it was at the first. */
  const readerScrollSeqRef = useRef(0);
  const underWayUntilRef = useRef(0);
  const targetRef = useRef<Target | null>(null);
  /** A scroll of ours the reader's input ended, to be finished if they stay: `moved` adds up their wheel turns. */
  const resumeRef = useRef<{ target: Target; moved: number; timer?: number } | null>(null);
  const touchRef = useRef<{ x: number; y: number } | null>(null);

  /** The scroller itself: the VList's root element. */
  const getScroller = useCallback(
    () => listContainerRef.current?.querySelector<HTMLElement>(':scope > [role="list"]') ?? null,
    [listContainerRef],
  );

  const cancelResume = useCallback(() => {
    window.clearTimeout(resumeRef.current?.timer);
    resumeRef.current = null;
  }, []);

  /** Every scroll to a row goes through here. */
  const goToRow = useCallback(
    (index: number, align: Align) => {
      cancelResume();
      const messages = messagesRef.current;
      const newest = align === "end" && index === messages.length - 1;
      targetRef.current = { id: messages[index]?.id, index, align, newest };
      underWayUntilRef.current = performance.now() + SCROLL_UNDER_WAY_MS;
      vlistRef.current?.scrollToIndex(index, { align });
    },
    [vlistRef, messagesRef, cancelResume],
  );

  /** A row or the viewport was measured: virtua goes on with a scroll that is under way. */
  const noteMeasured = useCallback(() => {
    const now = performance.now();
    if (now < underWayUntilRef.current) underWayUntilRef.current = now + SCROLL_UNDER_WAY_MS;
  }, []);

  const armResume = useCallback(() => {
    const resume = resumeRef.current;
    if (!resume) return;
    window.clearTimeout(resume.timer);
    resume.timer = window.setTimeout(() => {
      // A finger resting on the list still holds it.
      if (touchRef.current) return armResume();
      const { id, index, align, newest } = resume.target;
      const messages = messagesRef.current;
      // The newest row may be a newer one by now, and rows may have come in above the one we were going to.
      const found = messages.findIndex((m) => m.id === id);
      goToRow(newest ? messages.length - 1 : found < 0 ? index : found, align);
    }, QUIET_MS);
  }, [messagesRef, goToRow]);

  /** The reader scrolls, `moved` px down (Infinity: away for sure). */
  const yieldToReader = useCallback(
    (moved: number) => {
      readerScrollSeqRef.current += 1;
      const scroller = getScroller();
      if (performance.now() < underWayUntilRef.current && targetRef.current && scroller) {
        underWayUntilRef.current = 0;
        // virtua has no call to stop a scroll, but a new one replaces it. This one goes to wherever the reader is:
        // virtua hands the offset to the browser at each step, which reads it as a number only then (`valueOf`), so
        // no step moves anything.
        const readerOffset = { valueOf: () => scroller.scrollTop } as unknown as number;
        vlistRef.current?.scrollTo(readerOffset);
        resumeRef.current = { target: targetRef.current, moved: 0 };
      }
      const resume = resumeRef.current;
      if (!resume) return;
      resume.moved += moved;
      if (Math.abs(resume.moved) < WHEEL_AWAY_PX) armResume();
      else cancelResume();
    },
    [vlistRef, getScroller, armResume, cancelResume],
  );

  // The reader's scroll input. Not the scroll event: it does not say who scrolled, and virtua's own corrections cause
  // it too. Towards the end while pinned there is nowhere to go, so the list keeps following the newest.
  useEffect(() => {
    const container = listContainerRef.current;
    if (!container) return;
    const onWheel = (event: WheelEvent) => {
      const { deltaX, deltaY, deltaMode, ctrlKey, target } = event;
      // Ctrl + wheel zooms.
      if (ctrlKey || deltaY === 0 || Math.abs(deltaX) > Math.abs(deltaY)) return;
      if ((deltaY > 0 && pinnedRef.current) || takenInside(target, getScroller(), deltaY > 0)) return;
      yieldToReader(deltaMode === 0 ? deltaY : deltaMode === 1 ? deltaY * WHEEL_LINE_PX : Infinity);
    };
    const onTouchMove = (event: TouchEvent) => {
      const start = touchRef.current;
      const touch = event.touches[0];
      if (!start || !touch) return;
      const dx = touch.clientX - start.x;
      // Positive: the finger went up, which scrolls down.
      const dy = start.y - touch.clientY;
      if (dy === 0 || Math.abs(dx) > Math.abs(dy)) return;
      if ((dy > 0 && pinnedRef.current) || takenInside(event.target, getScroller(), dy > 0)) return;
      yieldToReader(Math.abs(dy) < TOUCH_AWAY_PX ? 0 : Infinity);
    };
    const onTouchStart = (event: TouchEvent) => {
      const touch = event.touches[0];
      touchRef.current = touch ? { x: touch.clientX, y: touch.clientY } : null;
      // On the target itself: a row that leaves the list takes its touch's end with it.
      const onEnd = (end: Event) => {
        if (!(end as TouchEvent).touches.length) touchRef.current = null;
      };
      event.target?.addEventListener("touchend", onEnd, { once: true });
      event.target?.addEventListener("touchcancel", onEnd, { once: true });
    };
    const onKeyDown = (event: KeyboardEvent) => {
      // The keys the browser scrolls with; the arrows, Home and End move the row focus. Space presses a button or a
      // link and types in a field.
      const space =
        event.key === " " &&
        !(event.target as Element).closest('button, a[href], input, textarea, select, [contenteditable], [role="button"]');
      const up = event.key === "PageUp" || (space && event.shiftKey);
      const down = event.key === "PageDown" || (space && !event.shiftKey);
      if (up || (down && !pinnedRef.current)) yieldToReader(Infinity);
    };
    const onPointerDown = (event: PointerEvent) => {
      // The scrollbar belongs to the scroller; a press on a row has the row as its target.
      if (event.target === getScroller()) yieldToReader(Infinity);
    };
    const passive = { passive: true };
    container.addEventListener("wheel", onWheel, passive);
    container.addEventListener("touchstart", onTouchStart, passive);
    container.addEventListener("touchmove", onTouchMove, passive);
    container.addEventListener("pointerdown", onPointerDown, passive);
    container.addEventListener("keydown", onKeyDown);
    return () => {
      container.removeEventListener("wheel", onWheel);
      container.removeEventListener("touchstart", onTouchStart);
      container.removeEventListener("touchmove", onTouchMove);
      container.removeEventListener("pointerdown", onPointerDown);
      container.removeEventListener("keydown", onKeyDown);
      cancelResume();
    };
  }, [listContainerRef, pinnedRef, getScroller, yieldToReader, cancelResume]);

  return {
    readerScrollSeqRef,
    getScroller,
    goToRow,
    cancelResume,
    noteMeasured,
    // The list scrolled: a reader still scrolling (momentum) has not stopped.
    noteScroll: armResume,
  };
}
