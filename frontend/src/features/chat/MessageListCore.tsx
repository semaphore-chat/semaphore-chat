import {
  forwardRef,
  useCallback,
  useEffect,
  useImperativeHandle,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent,
  type ReactNode,
  type RefObject,
} from "react";
import { VList, type VListHandle } from "virtua";
import { dayMarkers, shouldGroupWithPrevious } from "../../utils/messageGrouping";
import type { Message } from "../../types/message.type";
// constants/layout holds plain numbers, not a classic layout: the headless block's `**/Layout*` pattern matches it
// case-insensitively.
// eslint-disable-next-line no-restricted-imports -- a number, no classic UI (see above)
import { TYPING_INDICATOR_HEIGHT } from "../../constants/layout";
import { useReaderScroll } from "./useReaderScroll";

/** How close to the top (in item indices) triggers an older-page load. */
const LOAD_MORE_INDEX_PROXIMITY = 8;
/** How close to the end (in item indices) triggers a newer-page load (anchored mode). */
const LOAD_NEWER_INDEX_PROXIMITY = 8;
/** Loads asked for without a scroll that may go by with nothing landing. */
const AUTO_LOAD_TRIES = 3;
/** Distance from the bottom (px) within which the list is considered pinned. */
const BOTTOM_PIN_THRESHOLD_PX = 40;
/** Growth (px) of a rendered row that counts as growing (ignores sub-pixel layout noise). */
const ROW_GROWTH_EPSILON_PX = 0.5;
/** `clientHeight` is rounded to whole px, the observed border box is not: a difference up to this is the same height. */
const VIEWPORT_ROUNDING_PX = 1;
/**
 * Previous-array prefix scanned by the cap-eviction disambiguation
 * (`isCapEvictionAppend`): one more than the 50-message anchored "around"
 * page (useAnchoredMessages), the largest page a maxPages eviction can drop —
 * so a full-page eviction's new head, at previous index 50, is still covered.
 * Keep in sync with the anchored page sizes if they ever change.
 */
const CAP_EVICTION_SCAN_PREFIX = 51;

export interface MessageListCoreHandle {
  scrollToBottom: () => void;
  /** Bring a message into view (nearest edge); no-op if it isn't in the list. */
  scrollToMessage: (messageId: string) => void;
}

/** What a row needs from the list, besides its message (see `renderRow`). */
export interface MessageRowContext {
  /** The row's index in `orderedMessages`. */
  index: number;
  /** Same-author run within 5 min (utils/messageGrouping); never right below the unread divider. */
  grouped: boolean;
  /** The row's day is already named by a day separator above it. */
  dayShownAbove: boolean;
  /** A day separator goes above this row. */
  showDaySeparator: boolean;
  /** The unread divider goes above this row (the first unread message). */
  showUnreadDivider: boolean;
  unreadCount: number;
  /** The row is the search highlight / jump target. */
  isHighlighted: boolean;
  /** The row holds the list's one Tab stop (roving focus). */
  isRovingFocused: boolean;
  onRovingKeyDown: (event: KeyboardEvent<HTMLDivElement>, index: number) => void;
  onRovingFocus: (index: number) => void;
  /** The list's container: the fallback focus target when a row goes away. */
  listContainerRef: RefObject<HTMLDivElement | null>;
}

export interface MessageListCoreProps {
  /** Messages in chronological (oldest-first) render order. */
  orderedMessages: Message[];

  /**
   * Renders one row's content (separators, then the message). The row's focus
   * target carries `data-row-focus-target`, which roving focus looks for.
   */
  renderRow: (message: Message, ctx: MessageRowContext) => ReactNode;
  /** The older-page indicator, shown while `isLoadingMore`; it must not take layout space. */
  renderLoadingOlder?: () => ReactNode;
  /** The newer-page indicator, shown while `isLoadingNewer`; it must not take layout space. */
  renderLoadingNewer?: () => ReactNode;

  /** 'anchored' disables stick-to-bottom and centers on the jump target instead of homing to the bottom. */
  mode?: 'normal' | 'anchored';

  // Older pagination
  isLoadingMore: boolean;
  continuationToken?: string;
  onLoadMore?: () => Promise<void>;

  // Newer pagination (anchored mode)
  onLoadNewer?: () => Promise<unknown>;
  isLoadingNewer?: boolean;
  hasNewer?: boolean;
  /** The last older (or newer) page failed: it is not asked for again until the reader retries. */
  olderFailed?: boolean;
  newerFailed?: boolean;
  /** The failure and its retry, shown at the edge the page was loading into. */
  renderLoadFailed?: (edge: 'top' | 'bottom', retry: () => void) => React.ReactNode;

  // Unread divider
  unreadCount: number;
  lastReadIndex: number;

  // Search highlight / anchored jump target
  highlightMessageId?: string;
  highlightSeq?: number;

  /** Changing this (channel/DM switch) re-homes the list at the bottom (or centers, in anchored mode). */
  resetKey?: string;

  /**
   * Where a normal-mode list opens: at the newest row (`'end'`, the default: a conversation) or at the first
   * (`'start'`: a thread, its parent message first). Opened at the start, the list loads newer pages near its end
   * (`onLoadNewer` / `hasNewer`, as anchored mode does) and does not follow the bottom while a newer page exists.
   */
  startAt?: 'end' | 'start';

  /** Reports whether the list is pinned to the visual bottom (drives FABs). */
  onAtBottomChange?: (atBottom: boolean) => void;

  /**
   * Reports the currently visible item index range [start, end] on scroll,
   * and — since a list that fits the viewport never scrolls — the whole
   * range whenever such a list is measured or changes.
   * Consumed by read-tracking (fed to markAsRead) in MessageContainer.
   */
  onVisibleRangeChange?: (startIndex: number, endIndex: number) => void;

  /**
   * Reports where the unread divider's row is against the view, once the list has been positioned: on scroll, and
   * while everything fits. Not called while there is no divider among the loaded messages.
   */
  onUnreadDividerPosition?: (position: 'above' | 'visible' | 'below') => void;

  /** Escape (pressed while a row has roving focus, no menu open) returns
   * focus to the message composer — implemented by the caller since the
   * composer lives outside this component. */
  onEscapeToInput?: () => void;
}

/**
 * Virtualized message list built on virtua's {@link VList}: the scroll
 * machine both shells share. It owns no look: each row's content comes from
 * `renderRow(message, ctx)` and the page-load indicators from
 * `renderLoadingOlder/Newer()` (the classic list is
 * components/Message/VirtualMessageList, which renders MessageComponent rows
 * and MUI progress bars).
 *
 * virtua owns the scroll container and scroll position — the single renderer
 * for both normal and anchored (jump-to-message) modes. Key wiring:
 *
 * - **Prepend without a jump**: `shift` is set true on the render where an older
 *   page prepends (oldest id changes + length grows), so virtua maintains the
 *   position from the end instead of the start. Newer-page appends (anchored
 *   mode) change the newest id but not the oldest in the common case, so they
 *   never set `shift` — appending below the viewport needs no index-shift
 *   compensation. At the MESSAGE_MAX_PAGES cap, a newer-page append DOES also
 *   change the oldest id (a whole oldest page — up to 50 messages — is
 *   evicted, page-granular, not just its first message), producing the same
 *   oldest-id-changed signature as an older-page prepend-at-cap —
 *   disambiguated via bounded-prefix content membership (`isCapEvictionAppend`,
 *   next to `isPrepend`'s definition) so `shift` still stays false for the
 *   append.
 * - **Pagination is a condition, not an event**: a page is wanted while the reader is near that edge (or
 *   everything fits), there is one, none is loading and the last did not fail. It is checked on scroll, and
 *   without one after positioning, after rows and the viewport are measured, when a page lands and on retry.
 *   A hidden or zero-height list asks for nothing.
 * - **Older pagination**: near the top of the visible range, `onLoadMore` fires.
 * - **Newer pagination (anchored)**: near the end of the visible range,
 *   `onLoadNewer` fires (mirrors the older-load trigger; in-flight-guarded).
 * - **Stick-to-bottom**: normal mode only — a newer message appending while
 *   pinned scrolls to the last item, and so does a rendered row growing while
 *   pinned (a reaction added to the newest message, an image or GIF finishing
 *   loading, a link preview expanding: virtua keeps the scroll offset when a
 *   row in view resizes, so the bottom would move below the fold; the same
 *   row ResizeObserver as the visible-range report below detects it), and
 *   so does the list's own viewport changing height while pinned (a window
 *   resize or a phone rotating, the composer growing with a longer draft, a
 *   reply bar or the on-screen keyboard opening, a hidden pane shown again:
 *   the browser and virtua keep the scroll offset, i.e. the top edge, so a
 *   shorter viewport would leave the newest rows below it; #921). Unpinned,
 *   that top edge is the reader's place and is left alone. A growth larger
 *   than the reader's distance from the bottom clamps them to the bottom;
 *   that counts as pinned, so the next shrink keeps them at the newest (a
 *   reader that close to the end is treated like one at it). A list
 *   opened at the start with a newer page still to load is exempt from all
 *   three (see the stick-to-bottom effect below).
 *   Disabled in anchored mode (a newer page
 *   landing below the viewport must not yank the reader off their spot — see
 *   the stick-to-bottom effect below for the full rationale) and, for normal
 *   mode, effectively never fires while detached from the live edge either:
 *   the query layer (messageCacheUpdaters) never appends to a detached
 *   window, so `newestId` cannot change until a reset — no separate gate
 *   needed here.
 * - **Anchored initial centering**: the highlightMessageId/highlightSeq jump
 *   effect (also used for in-window normal-mode jumps) is the mechanism that
 *   centers on the anchor target — anchored sessions always start from a
 *   URL-driven jump, so a target is present in the common case. It also
 *   naturally covers re-anchoring to a different message while already
 *   anchored (a fresh highlightSeq bump), since it isn't gated on
 *   "first positioning only" the way the initial-positioning effect is.
 *   Both positioning paths use the double-rAF re-assert pattern (a single
 *   rAF races virtua's measurement readiness on first mount).
 * - **The reader wins**: a wheel turn, a touch drag, Page Up/Down, Space or a press on the scrollbar ends a scroll
 *   of ours that is still under way (see useReaderScroll), so starting to read back while the list opens, follows a
 *   new message or jumps to one does not end at that message.
 * - **atBottom**: derived on scroll from the scroller's live layout (its scrollTop, clientHeight and
 *   scrollHeight, not virtua's cached sizes, which lag a resize; #930), reported upward for FABs.
 * - **Visible range without scrolling**: read tracking is fed from the
 *   visible range, which virtua only reports through `onScroll`. A list short
 *   enough to fit the viewport never scrolls (scrolling to its last row is a
 *   no-op), so it would never be marked read. While the content fits, the
 *   whole range [0, len - 1] is reported instead whenever the rendered rows
 *   are measured or resized (a ResizeObserver on our own row elements: this
 *   covers opening the conversation, a new message arriving, a context
 *   switch) and whenever the consumer's callback changes (e.g. the socket
 *   connecting after mount). An overflowing list is left to `onScroll`.
 * - **Typing-indicator spacer**: the "X is typing..." line (TypingIndicator)
 *   floats over the bottom of this list, so the newest row carries a
 *   permanent `TYPING_INDICATOR_HEIGHT` spacer (always present, so no layout
 *   shift when typing starts or stops). It lives INSIDE the last row rather
 *   than as an extra VList item: virtua measures it as part of that row, so
 *   every `scrollToIndex(len - 1, { align: "end" })` (initial positioning,
 *   stick-to-bottom, scrollToBottom) lands at the true bottom, and item
 *   indices stay 1:1 with messages (visible-range read tracking, the
 *   load-newer proximity check, roving focus and day markers are unaffected).
 *
 * **Roving row focus**: exactly one row is in the natural Tab order at a
 * time (`focusedRowKey`, tracked by row identity — `clientId ?? id` — so it
 * survives prepends/appends/the optimistic id-swap without any manual index
 * shifting). ArrowUp/Down/Home/End move it; the target index is resolved to
 * a message, `scrollToIndex` brings it into virtua's real render window, and
 * a short rAF-retry loop focuses the row once it actually mounts. virtua's
 * `keepMounted` was investigated as an alternative and rejected: items kept
 * mounted outside the true visible window are rendered with
 * `visibility: hidden` (see virtua's Virtualizer item wrapper), and
 * hidden elements are not part of the focus order in any browser — so
 * `keepMounted` preserves component state across scroll but cannot itself
 * hold focus. Scrolling the target into the *real* window first is the only
 * way to land focus on it, which is what `moveFocus` below does. Concurrent
 * calls (a second arrow-key press before the first target has mounted) are
 * resolved by a supersession token so only the LATEST call's loop can ever
 * apply `.focus()` — see `moveFocus`'s own doc comment for the mechanism.
 *
 * Re-render note (pre-existing class, not introduced by this feature):
 * `MessageContainer`'s `useMessageListAnnouncer` batch-flush calls
 * `setAnnouncement`, which — like every other piece of state this
 * component's parent already owns (`atBottom`, loading flags, etc.) —
 * re-renders `MessageContainer` and cascades a re-render of this
 * (non-memoized) list. That's harmless here: `orderedMessages`
 * keeps its memoized reference, virtua's own diffing is cheap, and every row
 * (classic: `MessageComponent`) is wrapped in `React.memo` with an explicit
 * comparator, so the cascade stops there without re-rendering the list body.
 * Same category of re-render this component has always tolerated from its
 * parent; not a new performance concern from the announcer.
 */
const MessageListCore = forwardRef<MessageListCoreHandle, MessageListCoreProps>(
  (
    {
      orderedMessages,
      renderRow,
      renderLoadingOlder,
      renderLoadingNewer,
      mode = 'normal',
      isLoadingMore,
      continuationToken,
      onLoadMore,
      onLoadNewer,
      isLoadingNewer,
      hasNewer,
      olderFailed,
      newerFailed,
      renderLoadFailed,
      unreadCount,
      lastReadIndex,
      highlightMessageId,
      highlightSeq,
      resetKey,
      startAt = 'end',
      onAtBottomChange,
      onVisibleRangeChange,
      onUnreadDividerPosition,
      onEscapeToInput,
    },
    ref,
  ) => {
    const vlistRef = useRef<VListHandle>(null);
    const listContainerRef = useRef<HTMLDivElement>(null);
    const pinnedRef = useRef(true);
    const initialPositionedRef = useRef(false);

    // Prepend detection: compare against the previous render's first/length.
    const prevOldestIdRef = useRef<string | undefined>(undefined);
    const prevLenRef = useRef(0);
    const prevNewestIdRef = useRef<string | undefined>(undefined);
    // Previous render's full array — a bounded prefix (up to 51 elements) is
    // read, to disambiguate the at-cap case below (see isCapEvictionAppend).
    const prevMessagesRef = useRef<typeof orderedMessages>([]);

    const len = orderedMessages.length;
    const oldestId = orderedMessages[0]?.id;
    const newestId = orderedMessages[len - 1]?.id;

    // ── Roving row focus ──────────────────────────────────────────────
    // Tracked by row identity (matches the `rowKey` used below) rather than
    // a raw array index, so it survives prepends/appends/the optimistic
    // id-swap without any manual index-shifting.
    const [focusedRowKey, setFocusedRowKey] = useState<string | null>(null);
    const focusedIndex = useMemo(() => {
      if (focusedRowKey === null) return -1;
      return orderedMessages.findIndex(
        (m) => (m.clientId ?? m.id) === focusedRowKey,
      );
    }, [orderedMessages, focusedRowKey]);

    // Latest-value refs so the stable callbacks below (moveFocus, row
    // key/focus delegates) never need `orderedMessages`/`len` in their own
    // dependency arrays — keeps their identities stable across renders,
    // which matters since they're passed straight through to a
    // React.memo'd child (MessageComponent).
    const orderedMessagesRef = useRef(orderedMessages);
    orderedMessagesRef.current = orderedMessages;
    const onEscapeToInputRef = useRef(onEscapeToInput);
    onEscapeToInputRef.current = onEscapeToInput;

    // The reader's own scrolling wins over ours (see useReaderScroll).
    const { readerScrollSeqRef, getScroller, goToRow, cancelResume, noteMeasured, noteScroll } = useReaderScroll(
      vlistRef,
      listContainerRef,
      orderedMessagesRef,
      pinnedRef,
    );

    // moveFocus's rAF-retry supersession (see moveFocus's doc comment):
    // `focusRequestSeqRef` is bumped once per moveFocus call and captured by
    // that call's retry closure; `pendingFocusRafRef` tracks the currently
    // in-flight frame id so it can be cancelled outright (superseded by a
    // newer moveFocus call, or the component unmounting) rather than left to
    // self-abort on its own next tick.
    const focusRequestSeqRef = useRef(0);
    const pendingFocusRafRef = useRef(0);
    const cancelPendingFocusRaf = () => {
      if (pendingFocusRafRef.current) {
        cancelAnimationFrame(pendingFocusRafRef.current);
        pendingFocusRafRef.current = 0;
      }
    };

    // Default/fallback roving target: whenever `focusedRowKey` is unset
    // (initial mount), or no longer resolves to a loaded row (context/mode
    // switch swapped the data window entirely, the row was deleted, or it
    // was evicted at the pagination cap), fall back to a sensible default —
    // the newest row in normal mode, the centered row in anchored mode
    // (mirroring the initial-positioning effect above). This is a *pure*
    // derived value (useMemo, not an effect + setState): it only decides
    // what's DISPLAYED as the tabIndex=0 row this render. It deliberately
    // does not write the fallback back into `focusedRowKey` state — the
    // first genuine navigation (moveFocus/handleRowFocus) does that. An
    // earlier version computed this via an effect that called setState,
    // which scheduled an extra render on every eviction/context-switch;
    // since `isPrepend`'s baseline ref updates unconditionally after every
    // commit (not just "real" ones), that extra render re-derived
    // `isPrepend` against an already-advanced baseline and silently
    // flipped `shift` back to false one render after virtua needed to see
    // it true — corrupting the prepend/cap-eviction scroll-compensation
    // tests. A pure fallback avoids the extra render entirely.
    const effectiveFocusedIndex = useMemo(() => {
      if (focusedIndex !== -1) return focusedIndex;
      if (len === 0) return -1;
      if (mode === 'anchored') return Math.max(0, Math.floor((len - 1) / 2));
      return startAt === 'start' ? 0 : len - 1;
    }, [focusedIndex, len, mode, startAt]);

    /** Moves the roving target to `rawIndex` (clamped), scrolls it into
     * virtua's real render window, and imperatively focuses it once it
     * mounts (retried across a few animation frames — see the module doc
     * comment for why `keepMounted` alone can't do this).
     *
     * Each call spawns its own rAF-retry loop, and a fast second call
     * (another arrow-key press before the first loop's target has mounted)
     * would otherwise leave two independent loops running concurrently —
     * whichever's frame happens to fire LAST wins `.focus()`, which can
     * silently apply a stale, superseded target over the real current one.
     * Guarded with a supersession token (`focusRequestSeqRef`): each call
     * claims the next seq, and the retry closure aborts (no focus, no
     * further reschedule) the moment it observes a newer claim — that seq
     * guard alone is what guarantees only the latest call's loop can act.
     * The in-flight frame id is additionally tracked (`pendingFocusRafRef`)
     * so a superseded or unmounting loop is also cancelled outright rather
     * than left to self-abort on its next tick. */
    const moveFocus = useCallback((rawIndex: number) => {
      const messages = orderedMessagesRef.current;
      const targetLen = messages.length;
      if (targetLen === 0) return;
      const targetIndex = Math.max(0, Math.min(rawIndex, targetLen - 1));
      const targetMessage = messages[targetIndex];
      if (!targetMessage) return;

      setFocusedRowKey(targetMessage.clientId ?? targetMessage.id);
      goToRow(targetIndex, 'nearest');

      // Cancel any still-pending retry loop from a prior moveFocus call
      // before starting this one, and claim a fresh seq so that loop's
      // closure (if its frame is already mid-flight) recognizes it's stale.
      cancelPendingFocusRaf();
      const seq = ++focusRequestSeqRef.current;

      let attempts = 0;
      const tryFocus = () => {
        // Superseded by a newer moveFocus call (or a context/mode switch or
        // unmount — both also bump the seq)? Abort silently: no focus, no
        // reschedule. Checked BEFORE touching `pendingFocusRafRef`, so a
        // stale frame that slipped past cancellation can never zero the ref
        // while it holds the LIVE loop's pending frame id (which would
        // orphan that frame from the unmount cleanup). Correctness rests on
        // this seq guard alone; the cancelAnimationFrame calls are an
        // optimization that stops stale frames from firing at all.
        if (seq !== focusRequestSeqRef.current) return;
        pendingFocusRafRef.current = 0;
        const root = listContainerRef.current;
        if (root) {
          const rows = root.querySelectorAll<HTMLElement>('[data-message-id]');
          for (const row of rows) {
            if (row.dataset.messageId === targetMessage.id) {
              const focusTarget = row.querySelector<HTMLElement>(
                '[data-row-focus-target]',
              );
              if (focusTarget) {
                focusTarget.focus();
                // virtua mounts a far row hidden (visibility) until it is measured, and a hidden element takes no
                // focus: try again next frame until it has it. (No row target hands focus on to a child today; one
                // that did would be refocused for these few frames.)
                if (document.activeElement === focusTarget) return;
              }
              break;
            }
          }
        }
        attempts += 1;
        if (attempts < 12) {
          pendingFocusRafRef.current = requestAnimationFrame(tryFocus);
        }
      };
      pendingFocusRafRef.current = requestAnimationFrame(tryFocus);
    }, [goToRow]);

    const handleRowKeyDown = useCallback(
      (event: KeyboardEvent<HTMLDivElement>, index: number) => {
        // Alt, Ctrl and Meta chords belong to the screen's shortcuts (Alt+↑/↓ walks channels), not the list.
        if (event.altKey || event.ctrlKey || event.metaKey) return;
        switch (event.key) {
          case 'ArrowDown':
            event.preventDefault();
            moveFocus(index + 1);
            break;
          case 'ArrowUp':
            event.preventDefault();
            moveFocus(index - 1);
            break;
          case 'Home':
            event.preventDefault();
            moveFocus(0);
            break;
          case 'End':
            event.preventDefault();
            moveFocus(orderedMessagesRef.current.length - 1);
            break;
          case 'Escape':
            event.preventDefault();
            onEscapeToInputRef.current?.();
            break;
          default:
            break;
        }
      },
      [moveFocus],
    );

    const handleRowFocus = useCallback((index: number) => {
      const message = orderedMessagesRef.current[index];
      if (!message) return;
      setFocusedRowKey(message.clientId ?? message.id);
    }, []);

    // At MESSAGE_MAX_PAGES, TanStack evicts pages from the end OPPOSITE the
    // fetch direction, and eviction is PAGE-granular (an entire page — up to
    // the around-page's 50-message size — is dropped at once, not a single
    // message). In normal mode there is only one fetch direction (older), so
    // an older-page load that crosses the cap always evicts the newest page
    // — "oldestId changed" unambiguously means a prepend there.
    //
    // Anchored mode fetches BOTH directions, so that same id-change
    // signature is ambiguous: a newer-page load crossing the cap evicts the
    // OLDEST page (newer pages are prepended to the query's page array via
    // fetchPreviousPage, and TanStack drops from the opposite/tail end) —
    // this is an append, not a prepend, even though oldestId changes exactly
    // like the genuine prepend-at-cap case. Pure id/length comparison can't
    // tell them apart; only content overlap can — and since eviction is
    // page-granular, the new head can land anywhere in the previous array's
    // first ~50 elements, not just its second element.
    //
    // Distinguish via bounded membership: a genuine append-at-cap's new head
    // id always already existed somewhere in the previous array (it's just
    // the previous array with its evicted prefix removed and a new page
    // appended), so it's found within `prevMessages.slice(0, 51)` (51 =
    // one more than the 50-message max page size, so a full-page eviction's
    // new head — at previous index 50 — is still covered). A genuine
    // prepend-at-cap's new head is always a brand-new id from a
    // never-before-loaded page, so it can never satisfy this membership
    // check. This holds regardless of length — a partial-page eviction
    // (fewer messages evicted than appended) grows `len`, but the new head's
    // previous-array membership is unaffected by that.
    const prevMessages = prevMessagesRef.current;
    const isCapEvictionAppend =
      oldestId !== undefined &&
      prevMessages
        .slice(0, CAP_EVICTION_SCAN_PREFIX)
        .some((message) => message.id === oldestId);

    // True on the render immediately after an older page prepended at the start.
    // At the MESSAGE_MAX_PAGES cap, a prepend adds an older page but evicts the
    // newest page, so `len` stays unchanged — we can't require `len > prevLen`.
    // Instead require `len >= prevLen` (deleting only the oldest message shrinks
    // `len` and is correctly excluded) alongside a defined previous oldest id
    // (guards the context-switch reset, where it's `undefined`) that changed.
    // Anchored-mode newer-page appends leave `oldestId` untouched in the
    // common case, so they are correctly excluded from this too. At the cap
    // they DO change `oldestId` (see isCapEvictionAppend above) — excluded
    // explicitly, since that's an append wearing the prepend's id signature.
    const isPrepend =
      prevOldestIdRef.current !== undefined &&
      oldestId !== prevOldestIdRef.current &&
      len >= prevLenRef.current &&
      !isCapEvictionAppend;

    const scrollToBottom = useCallback(() => {
      if (len > 0) goToRow(len - 1, "end");
    }, [len, goToRow]);

    const scrollToMessage = useCallback((messageId: string) => {
      const index = orderedMessagesRef.current.findIndex((m) => m.id === messageId);
      if (index >= 0) goToRow(index, "nearest");
    }, [goToRow]);

    useImperativeHandle(ref, () => ({ scrollToBottom, scrollToMessage }), [scrollToBottom, scrollToMessage]);

    // ── Visible range while the whole list fits (see the module doc) ──
    const onVisibleRangeChangeRef = useRef(onVisibleRangeChange);
    onVisibleRangeChangeRef.current = onVisibleRangeChange;

    // Not before the list has scrolled to where it opens: until then it stands at the top, over an old divider.
    const settledRef = useRef(false);
    const dividerRef = useRef({ unreadCount, lastReadIndex, report: onUnreadDividerPosition });
    dividerRef.current = { unreadCount, lastReadIndex, report: onUnreadDividerPosition };
    const reportDivider = useCallback(() => {
      const handle = vlistRef.current;
      const { unreadCount: unread, lastReadIndex: lastRead, report } = dividerRef.current;
      if (!settledRef.current || !handle || !report || unread <= 0 || lastRead === -1) return;
      const index = lastRead + 1;
      if (index >= orderedMessagesRef.current.length || handle.viewportSize <= 0) return;
      // Pinned but not at the end yet: a scroll there is still on its way, and what is in view now means nothing.
      if (pinnedRef.current && handle.scrollSize - handle.scrollOffset - handle.viewportSize >= BOTTOM_PIN_THRESHOLD_PX) return;
      const top = handle.getItemOffset(index);
      report(
        top < handle.scrollOffset - 1 ? 'above' : top >= handle.scrollOffset + handle.viewportSize ? 'below' : 'visible',
      );
    }, []);
    // Asks for the next page without a scroll (see the module doc); set below, where the loading lives.
    const checkPagesRef = useRef<() => void>(() => {});
    const settle = useCallback(() => {
      settledRef.current = true;
      requestAnimationFrame(reportDivider);
      checkPagesRef.current();
    }, [reportDivider]);
    useEffect(() => {
      reportDivider();
    }, [unreadCount, lastReadIndex, onUnreadDividerPosition, reportDivider]);

    /** Reports [0, len - 1] when every row fits the viewport, where no
     * scroll event will ever report it. Waits for virtua to measure the
     * viewport; virtua's scrollSize is max(content, viewport), so the content
     * fits exactly when the two are equal. */
    const reportRangeIfFits = useCallback(() => {
      const handle = vlistRef.current;
      const report = onVisibleRangeChangeRef.current;
      const count = orderedMessagesRef.current.length;
      if (!handle || !report || count === 0) return;
      const { scrollSize, viewportSize } = handle;
      if (viewportSize <= 0 || scrollSize - viewportSize >= 1) return;
      report(0, count - 1);
    }, []);

    // Stay pinned when a rendered row grows (see the module doc): read by the
    // row observer below, which is created once.
    const scrollToBottomRef = useRef(scrollToBottom);
    scrollToBottomRef.current = scrollToBottom;
    const modeRef = useRef(mode);
    modeRef.current = mode;
    // The observer below is created once, so it reads these through refs: the gate the stick-to-bottom effect
    // applies (a list opened at the start with a newer page still to load is not at the live edge).
    const startAtRef = useRef(startAt);
    startAtRef.current = startAt;
    const hasNewerRef = useRef(hasNewer);
    hasNewerRef.current = hasNewer;
    // Last seen height per rendered row element. A row without an entry has
    // just mounted: its first notification is a measurement, not growth.
    const rowHeightsRef = useRef(new WeakMap<Element, number>());

    // One ResizeObserver for the rendered rows: our own row elements,
    // attached through `observeRow` as virtua mounts them (their first
    // notification is the initial measurement). Created in a layout effect,
    // after virtua created its own observer during its child layout effects,
    // so within a delivery virtua has already recorded the new sizes by the
    // time this one runs (observers are notified in creation order).
    const rowObserverRef = useRef<ResizeObserver | null>(null);
    useLayoutEffect(() => {
      if (typeof ResizeObserver === "undefined") return;
      const observer = new ResizeObserver((entries) => {
        noteMeasured();
        const heights = rowHeightsRef.current;
        let grew = false;
        for (const entry of entries) {
          const height = entry.borderBoxSize?.[0]?.blockSize ?? entry.contentRect.height;
          const previous = heights.get(entry.target);
          heights.set(entry.target, height);
          if (previous !== undefined && height > previous + ROW_GROWTH_EPSILON_PX) grew = true;
        }
        // virtua keeps the scroll offset when a row in view grows (it only
        // compensates for rows entirely above the viewport), so the bottom
        // moves down out of view. Follow it while pinned, like the
        // stick-to-bottom on a new message (normal mode only, same reasons).
        // A shrinking row needs nothing: the browser clamps a scrollTop past
        // the new end, so a pinned list stays at the bottom.
        if (
          grew &&
          modeRef.current === 'normal' &&
          // Opened at the start with a newer page still to load: the loaded end is not the live edge (same
          // gate as the stick-to-bottom effect).
          !(startAtRef.current === 'start' && hasNewerRef.current) &&
          pinnedRef.current
        ) {
          scrollToBottomRef.current();
        }
        reportRangeIfFits();
        reportDivider();
        checkPagesRef.current();
      });
      rowObserverRef.current = observer;
      // Rows that mounted before the observer existed.
      listContainerRef.current
        ?.querySelectorAll("[data-message-id]")
        .forEach((row) => observer.observe(row));
      return () => {
        observer.disconnect();
        rowObserverRef.current = null;
      };
    }, [reportRangeIfFits, noteMeasured, reportDivider]);

    // Row ref. React 19 calls the returned cleanup when the row unmounts
    // (virtua recycling it, or the message going away) instead of calling
    // the ref with null. The cleanup is returned even when there is no
    // observer yet, and resolves the observer when it runs, because a row
    // can be observed later by the effect above (rows that mounted first, or
    // after the effect re-ran with a new observer).
    const observeRow = useCallback((row: HTMLDivElement | null) => {
      if (!row) return;
      rowObserverRef.current?.observe(row);
      return () => {
        rowObserverRef.current?.unobserve(row);
      };
    }, []);

    // The list height the viewport observer below last acted on (null before its first notification). While the
    // scroller's live height differs from it, a resize is laid out but not yet handled (see handleScroll).
    const handledViewportHeightRef = useRef<number | null>(null);

    // Stay pinned when the list's viewport changes height (see the module
    // doc). It watches the scroller, not the container: a "Couldn't load" row
    // beside the VList takes some of the container's height. Created in a layout effect after virtua's own
    // viewport observer (its child layout effects run first), so within a
    // delivery virtua already has the new viewport size when this scrolls,
    // and before the scroll event of any offset change virtua made in the
    // same delivery, so `pinnedRef` still says where the reader was.
    useLayoutEffect(() => {
      const scroller = getScroller();
      if (!scroller || typeof ResizeObserver === "undefined") return;
      const observer = new ResizeObserver((entries) => {
        noteMeasured();
        const entry = entries[entries.length - 1];
        const next = entry.borderBoxSize?.[0]?.blockSize ?? entry.contentRect.height;
        const previous = handledViewportHeightRef.current;
        if (previous === null) {
          // The first notification is the initial measurement (initial positioning owns that).
          handledViewportHeightRef.current = next;
          return;
        }
        if (next === 0) {
          // A hidden list has nothing to show; coming back from 0 is a fresh measurement of the shown list.
          handledViewportHeightRef.current = next;
          return;
        }
        // Ignore sub-pixel layout noise, but keep the last stored height as the baseline: comparing each noise-
        // sized step against the previous notification would swallow a run of them that adds up to a real change.
        if (Math.abs(next - previous) <= ROW_GROWTH_EPSILON_PX) return;
        handledViewportHeightRef.current = next;
        if (
          modeRef.current !== 'normal' ||
          // Opened at the start with a newer page still to load: the loaded end is not the live edge (same
          // gate as the stick-to-bottom effect).
          (startAtRef.current === 'start' && hasNewerRef.current) ||
          !initialPositionedRef.current
        ) {
          return;
        }
        if (pinnedRef.current) scrollToBottomRef.current();
        checkPagesRef.current();
      });
      observer.observe(scroller);
      return () => {
        observer.disconnect();
        handledViewportHeightRef.current = null;
      };
    }, [noteMeasured, getScroller]);

    /** How far the reader is from the end, by the scroller's live layout (see handleScroll). */
    const distanceFromBottom = useCallback(
      (offset?: number) => {
        const scroller = getScroller();
        if (scroller && scroller.clientHeight > 0) {
          return scroller.scrollHeight - scroller.scrollTop - scroller.clientHeight;
        }
        const handle = vlistRef.current;
        return handle ? handle.scrollSize - (offset ?? handle.scrollOffset) - handle.viewportSize : 0;
      },
      [getScroller],
    );

    // A new consumer callback (markAsRead is re-created when the socket
    // connects or read tracking is enabled) gets the current range too.
    useEffect(() => {
      reportRangeIfFits();
    }, [onVisibleRangeChange, reportRangeIfFits]);

    // Pending positioning frames (initial positioning AND the highlight/anchor
    // jump below share this — they're mutually exclusive in any given commit).
    // Kept in a ref and cancelled only on unmount, context switch, or mode
    // change — NOT when `len` changes: a prepend can land between scheduling
    // and the frame firing (the anchor-restore case is exactly when the user
    // is near the top), and cancelling then would drop the positioning entirely.
    const positioningRafsRef = useRef<[number, number]>([0, 0]);
    /** The `highlightSeq` of the last jump the list went to (the jump effect below). */
    const lastScrolledSeqRef = useRef(0);
    const cancelPositioningRafs = () => {
      cancelAnimationFrame(positioningRafsRef.current[0]);
      cancelAnimationFrame(positioningRafsRef.current[1]);
      positioningRafsRef.current = [0, 0];
    };

    // Guards older-page loads between the call and the next render with
    // isLoadingMore=true (scroll events can arrive faster than React commits).
    const loadOlderInFlightRef = useRef(false);
    // Same, for newer-page loads (anchored mode).
    const loadNewerInFlightRef = useRef(false);

    // Re-home when switching contexts (channel/DM) OR flipping between normal
    // and anchored mode. A mode flip swaps the underlying data source entirely
    // (normal-window cache vs. anchored-window cache) — oldest/newest ids can
    // both change without it being a real prepend/append, so the prepend and
    // stick-to-bottom baselines must reset alongside positioning. The parent
    // is notified immediately so FAB state doesn't stay stale until the first
    // scroll event.
    useEffect(() => {
      cancelPositioningRafs();
      cancelResume();
      initialPositionedRef.current = false;
      settledRef.current = false;
      pinnedRef.current = true;
      loadOlderInFlightRef.current = false;
      loadNewerInFlightRef.current = false;
      prevOldestIdRef.current = undefined;
      prevLenRef.current = 0;
      prevNewestIdRef.current = undefined;
      prevMessagesRef.current = [];
      // Roving focus: a context switch (new channel/DM) obviously must not
      // carry over the old context's focused row. A bare mode switch
      // (normal <-> anchored) within the SAME context needs the same reset
      // even though the previously-focused message id can still resolve in
      // the new data window (normal-window cache vs. anchored-window cache
      // overlap) — carrying it over would silently land tabIndex=0 on
      // whatever row happened to occupy that id, rather than the mode's own
      // sensible default (newest in normal, centered in anchored). Cleared
      // here (not left to the pure `effectiveFocusedIndex` fallback alone)
      // so the fallback's "nothing explicitly focused" case is actually
      // true again after a mode flip, not just papered over by the fallback
      // still resolving the stale key to a live row.
      setFocusedRowKey(null);
      // Kill any in-flight moveFocus retry loop from the previous
      // context/mode: cancel its pending frame, and bump the supersession
      // seq so a frame already dequeued past cancellation self-aborts.
      cancelPendingFocusRaf();
      focusRequestSeqRef.current += 1;
      onAtBottomChange?.(true);
    }, [resetKey, mode, onAtBottomChange, cancelResume]);

    // Cancel any pending positioning AND roving-focus retry frames on
    // unmount — an in-flight moveFocus rAF loop must not keep querying
    // (or scheduling further frames against) a torn-down listContainerRef.
    // The seq bump invalidates any frame that has already been dequeued and
    // can no longer be cancelled (see tryFocus's seq guard).
    useEffect(() => {
      return () => {
        cancelPositioningRafs();
        cancelPendingFocusRaf();
        focusRequestSeqRef.current += 1;
        // The jump whose frames were just cancelled has not happened: StrictMode mounts the same list again.
        lastScrolledSeqRef.current = 0;
      };
    }, []);

    // highlightMessageId as of the latest render, read (not depended on) by
    // the initial-positioning effect below so it can detect "no jump target"
    // without re-running positioning on every highlight change.
    const highlightMessageIdRef = useRef(highlightMessageId);
    highlightMessageIdRef.current = highlightMessageId;

    // Initial positioning once data is present.
    // - Normal mode: jump to the newest message (bottom).
    // - Anchored mode: the highlightMessageId/highlightSeq effect below owns
    //   centering on the jump target — anchored sessions always start from a
    //   URL-driven jump, so a target is present in the common case. This
    //   effect only handles the rare fallback where the 3s highlight flash
    //   already expired before the anchored ("around") fetch resolved: land
    //   mid-list and release the pagination suppression, mirroring the legacy
    //   behavior for that race.
    useEffect(() => {
      if (initialPositionedRef.current || len === 0) return;
      const handle = vlistRef.current;
      if (!handle) return;

      if (mode === 'anchored') {
        if (highlightMessageIdRef.current) return;
        const idx = Math.max(0, Math.floor((len - 1) / 2));
        const raf1 = requestAnimationFrame(() => {
          goToRow(idx, "center");
          const readerSeq = readerScrollSeqRef.current;
          positioningRafsRef.current[1] = requestAnimationFrame(() => {
            if (readerSeq === readerScrollSeqRef.current) goToRow(idx, "center");
            settle();
          });
        });
        positioningRafsRef.current = [raf1, 0];
        pinnedRef.current = false;
        initialPositionedRef.current = true;
        onAtBottomChange?.(false);
        return;
      }

      if (startAt === 'start') {
        // Opened at the first row (a thread): pinned only when everything fits, so a reply arriving in a short
        // thread still follows the bottom.
        const fits = () => handle.scrollSize - handle.viewportSize < BOTTOM_PIN_THRESHOLD_PX;
        const raf1 = requestAnimationFrame(() => {
          goToRow(0, "start");
          const readerSeq = readerScrollSeqRef.current;
          positioningRafsRef.current[1] = requestAnimationFrame(() => {
            if (readerSeq === readerScrollSeqRef.current) goToRow(0, "start");
            pinnedRef.current = fits();
            onAtBottomChange?.(pinnedRef.current);
            settle();
          });
        });
        positioningRafsRef.current = [raf1, 0];
        pinnedRef.current = false;
        initialPositionedRef.current = true;
        return;
      }

      // Positioning is deferred a frame (VList hasn't initialized/measured at
      // mount — an immediate scrollToIndex can be a no-op) and re-asserted a
      // second frame later, after the first measurement pass corrects the
      // estimated offsets.
      const raf1 = requestAnimationFrame(() => {
        goToRow(len - 1, "end");
        const readerSeq = readerScrollSeqRef.current;
        positioningRafsRef.current[1] = requestAnimationFrame(() => {
          if (readerSeq === readerScrollSeqRef.current) goToRow(len - 1, "end");
          settle();
        });
      });
      positioningRafsRef.current = [raf1, 0];
      pinnedRef.current = true;
      initialPositionedRef.current = true;
      onAtBottomChange?.(true);
      // highlightMessageId is read via a ref (not a dep) so this effect
      // doesn't re-run on every highlight change — only at the start of a
      // positioning epoch. resetKey/mode are deps so a context/mode switch
      // re-positions even when the new context has the same message count.
    }, [len, resetKey, mode, onAtBottomChange, startAt, goToRow, readerScrollSeqRef, settle]);

    // Stick-to-bottom: a newer message appended while pinned (not a prepend), or rows added above the newest one
    // with the first row unchanged (messages missed during a disconnect, #839).
    // Normal mode ONLY: in anchored mode a newest-id change means a newer page
    // was appended below the viewport (loaded via onLoadNewer) — it needs no
    // correction, and forcing the scroll to the bottom would teleport the
    // reader past the loaded page, immediately re-trigger the newer-load
    // proximity check, and cascade newer loads all the way to the present.
    // (Detached-from-live-edge in normal mode needs no separate gate: the
    // query layer never appends to a detached window, so newestId cannot
    // change there until a reset.)
    useEffect(() => {
      // An optimistic row keeps its `clientId` when it gets the server's id: not a new row.
      const rowId = (m: (typeof orderedMessages)[number]) => m.clientId ?? m.id;
      const addedAbove = () => {
        if (oldestId !== prevOldestIdRef.current) return false;
        const before = new Set(prevMessagesRef.current.map(rowId));
        return orderedMessages.some((m) => !before.has(rowId(m)));
      };
      if (
        mode === 'normal' &&
        // Opened at the start with a newer page still to load: the loaded end is not the live edge.
        !(startAt === 'start' && hasNewer) &&
        prevNewestIdRef.current !== undefined &&
        pinnedRef.current &&
        !isPrepend &&
        (newestId !== prevNewestIdRef.current || addedAbove())
      ) {
        // Defer to let virtua measure the new row before scrolling to it, unless the reader scrolls away before that
        // (the scroll event of a turn of the wheel comes before the frame's callbacks).
        const readerSeq = readerScrollSeqRef.current;
        requestAnimationFrame(() => {
          if (pinnedRef.current || readerSeq === readerScrollSeqRef.current) scrollToBottom();
        });
      }
      prevNewestIdRef.current = newestId;
      // isPrepend is derived from the same inputs; intentionally not a dep.
      // eslint-disable-next-line react-hooks/exhaustive-deps
    }, [orderedMessages, newestId, scrollToBottom, mode, startAt]);

    // Record prepend baselines AFTER the render that consumed them.
    useEffect(() => {
      prevOldestIdRef.current = oldestId;
      prevLenRef.current = len;
      prevMessagesRef.current = orderedMessages;
    });

    // Jump-to-message / anchored initial centering (once per highlightSeq,
    // mirroring the legacy hook's seq-gating so re-clicks re-scroll but
    // pagination re-renders don't). Centers the target; the row mounts as it
    // enters virtua's window and its `${id}-hl-${seq}` key remounts it,
    // (re)starting the CSS flash. Double-rAF re-assert: a single rAF can race
    // virtua's measurement readiness, especially for a freshly-mounted
    // anchored window.
    useEffect(() => {
      if (
        !highlightMessageId ||
        highlightSeq === undefined ||
        highlightSeq <= lastScrolledSeqRef.current
      ) {
        return;
      }
      const handle = vlistRef.current;
      if (!handle) return;
      const idx = orderedMessages.findIndex((m) => m.id === highlightMessageId);
      if (idx < 0) return;

      cancelPositioningRafs();
      // The jump decides where the reader is, not the end. Said here and not left to the scroll event: a list that
      // already stands at the row gets none, and the next row to grow would pull it down.
      pinnedRef.current = false;
      initialPositionedRef.current = true;
      if (mode === 'anchored') onAtBottomChange?.(false);
      const raf1 = requestAnimationFrame(() => {
        goToRow(idx, "center");
        const readerSeq = readerScrollSeqRef.current;
        positioningRafsRef.current[1] = requestAnimationFrame(() => {
          if (readerSeq === readerScrollSeqRef.current) goToRow(idx, "center");
          if (mode === 'normal') {
            // A row at the end (the newest message): the list follows new ones from there.
            pinnedRef.current = distanceFromBottom() < BOTTOM_PIN_THRESHOLD_PX;
            onAtBottomChange?.(pinnedRef.current);
          }
          settle();
        });
      });
      positioningRafsRef.current = [raf1, 0];
      lastScrolledSeqRef.current = highlightSeq;
    }, [
      highlightMessageId,
      highlightSeq,
      orderedMessages,
      mode,
      onAtBottomChange,
      goToRow,
      readerScrollSeqRef,
      settle,
      distanceFromBottom,
    ]);

    // ── Pages (see the module doc) ──
    const wantsNewer = mode === 'anchored' || startAt === 'start';
    const canLoadOlder = !isLoadingMore && !olderFailed && !!continuationToken && !!onLoadMore;
    const canLoadNewer = wantsNewer && !isLoadingNewer && !newerFailed && !!hasNewer && !!onLoadNewer;
    const pagesRef = useRef({ canLoadOlder, canLoadNewer, onLoadMore, onLoadNewer, oldestKey: '', newestKey: '' });
    pagesRef.current = {
      canLoadOlder,
      canLoadNewer,
      onLoadMore,
      onLoadNewer,
      oldestKey: `${oldestId}|${continuationToken}`,
      newestKey: `${newestId}`,
    };
    // A request that changes nothing is not repeated for ever: a few goes at one page, then the reader has to ask.
    const olderTriesRef = useRef({ key: '', count: 0 });
    const newerTriesRef = useRef({ key: '', count: 0 });

    const loadOlder = useCallback(() => {
      const load = pagesRef.current.onLoadMore;
      if (loadOlderInFlightRef.current || !load) return;
      loadOlderInFlightRef.current = true;
      void load().finally(() => {
        loadOlderInFlightRef.current = false;
        checkPagesRef.current();
      });
    }, []);
    const loadNewer = useCallback(() => {
      const load = pagesRef.current.onLoadNewer;
      if (loadNewerInFlightRef.current || !load) return;
      loadNewerInFlightRef.current = true;
      void load().finally(() => {
        loadNewerInFlightRef.current = false;
        checkPagesRef.current();
      });
    }, []);

    const checkPages = useCallback(() => {
      const handle = vlistRef.current;
      const count = orderedMessagesRef.current.length;
      if (!handle || !settledRef.current || count === 0 || handledViewportHeightRef.current === 0) return;
      const pages = pagesRef.current;
      const { scrollSize, viewportSize, scrollOffset } = handle;
      if (viewportSize <= 0 || !(pages.canLoadOlder || pages.canLoadNewer)) return;
      const fits = scrollSize - viewportSize < 1;
      const startIndex = fits ? 0 : handle.findItemIndex(scrollOffset);
      const endIndex = fits ? count - 1 : handle.findItemIndex(scrollOffset + viewportSize);
      const attempt = (tries: { key: string; count: number }, key: string, load: () => void) => {
        if (tries.key !== key) Object.assign(tries, { key, count: 0 });
        if (tries.count >= AUTO_LOAD_TRIES) return;
        tries.count += 1;
        load();
      };
      if (pages.canLoadOlder && !loadOlderInFlightRef.current && startIndex <= LOAD_MORE_INDEX_PROXIMITY) {
        attempt(olderTriesRef.current, pages.oldestKey, loadOlder);
      }
      if (pages.canLoadNewer && !loadNewerInFlightRef.current && endIndex >= count - 1 - LOAD_NEWER_INDEX_PROXIMITY) {
        attempt(newerTriesRef.current, pages.newestKey, loadNewer);
      }
    }, [loadOlder, loadNewer]);

    // Deferred two frames, so that virtua has placed what just landed: before that the list still looks as if it
    // were at the top, and every page would ask for the next.
    const checkRafsRef = useRef<[number, number]>([0, 0]);
    checkPagesRef.current = () => {
      cancelAnimationFrame(checkRafsRef.current[0]);
      cancelAnimationFrame(checkRafsRef.current[1]);
      checkRafsRef.current[0] = requestAnimationFrame(() => {
        checkRafsRef.current[1] = requestAnimationFrame(checkPages);
      });
    };
    useEffect(() => {
      const frames = checkRafsRef.current;
      return () => {
        cancelAnimationFrame(frames[0]);
        cancelAnimationFrame(frames[1]);
      };
    }, []);
    useEffect(() => {
      checkPagesRef.current();
    }, [len, oldestId, newestId, canLoadOlder, canLoadNewer, continuationToken, resetKey, mode]);

    const retryPage = useCallback(
      (edge: 'top' | 'bottom') => (edge === 'top' ? loadOlder() : loadNewer()),
      [loadOlder, loadNewer],
    );

    const handleScroll = useCallback(
      (offset: number) => {
        const handle = vlistRef.current;
        if (!handle) return;
        noteScroll();

        const { viewportSize } = handle;
        // Pinned or not comes from the scroller's live layout, not virtua's cached sizes (#930). virtua records a new
        // viewport size only when its ResizeObserver runs, and the scroll event of the browser clamping `scrollTop`
        // after the list got taller can arrive first: with the old, shorter viewport a reader at the very bottom
        // looked hundreds of px above it, was unpinned, and the next shrink left them stranded. Without layout (a
        // hidden list, or jsdom) virtua's sizes are all there is.
        const scroller = getScroller();
        const live = scroller !== null && scroller.clientHeight > 0;
        // A height change laid out but not yet handled by the viewport observer (the scroll event and the observer
        // come in either order): the observer decides from where the reader was before it, so the scroll event may
        // pin a reader it finds at the bottom but not unpin one (after a shrink a pinned reader is briefly above
        // the new bottom, until the observer scrolls them back down).
        const handledHeight = handledViewportHeightRef.current;
        const resizePending =
          live && handledHeight !== null && Math.abs(scroller.clientHeight - handledHeight) > VIEWPORT_ROUNDING_PX;
        const atBottom = distanceFromBottom(offset) < BOTTOM_PIN_THRESHOLD_PX || (resizePending && pinnedRef.current);
        pinnedRef.current = atBottom;
        onAtBottomChange?.(atBottom);

        const startIndex = handle.findItemIndex(offset);
        const endIndex = handle.findItemIndex(offset + viewportSize);
        onVisibleRangeChange?.(startIndex, endIndex);
        reportDivider();

        // The reader moved: a page near either edge is asked for afresh.
        if (initialPositionedRef.current) {
          const pages = pagesRef.current;
          if (pages.canLoadOlder && startIndex <= LOAD_MORE_INDEX_PROXIMITY) loadOlder();
          if (pages.canLoadNewer && endIndex >= len - 1 - LOAD_NEWER_INDEX_PROXIMITY) loadNewer();
        }
      },
      [
        onAtBottomChange,
        onVisibleRangeChange,
        len,
        getScroller,
        distanceFromBottom,
        noteScroll,
        reportDivider,
        loadOlder,
        loadNewer,
      ],
    );

    // Where DaySeparators go, and whether each row's day is already named by
    // one above it (header then shows "4:12 PM", not "Yesterday 4:12 PM").
    const dayRows = dayMarkers(orderedMessages);

    return (
      <div
        ref={listContainerRef}
        data-testid="virtual-scroll-container"
        // Not in the natural Tab order — only a fallback focus target for
        // the context-menu restore when a row is removed while its menu is
        // still closing (see MessageComponent's listContainerRef usage).
        tabIndex={-1}
        style={{
          flex: 1,
          minHeight: 0,
          display: "flex",
          flexDirection: "column",
          position: "relative",
        }}
      >
        {/* role="list"/"listitem" rather than the ARIA "feed" pattern:
            feed's aria-posinset/aria-setsize imply an honest, stable total
            item count, which this virtualized + paginated + cap-evicted
            window can't provide (the loaded window's size isn't the
            channel's total message count, and it shrinks/grows via
            eviction independent of user action). Feed's Ctrl+Arrow
            per-article navigation model also doesn't fit — rows aren't
            independently-landmarked articles, they're moved between via the
            plain roving-tabindex Arrow keys implemented here. A plain list
            with an aria-label, one listitem per row, correctly conveys
            "a list of messages" without those false guarantees. */}
        {/* A failed page takes its own room beside the list (not over it): a short list could not scroll out from under. */}
        {olderFailed && !isLoadingMore && renderLoadFailed?.('top', () => retryPage('top'))}
        <VList
          ref={vlistRef}
          role="list"
          aria-label="Messages"
          aria-busy={isLoadingMore || Boolean(isLoadingNewer)}
          shift={isPrepend}
          onScroll={handleScroll}
          style={{ flex: 1, minHeight: 0 }}
        >
          {orderedMessages.map((message, index) => {
            const isHighlighted = highlightMessageId === message.id;
            const showDividerBefore =
              unreadCount > 0 && lastReadIndex !== -1 && index === lastReadIndex + 1;
            const prevMessage = index > 0 ? orderedMessages[index - 1] : undefined;
            const { separator: showDaySeparator, dayShownAbove } = dayRows[index];
            // Same-author run within 5 min (see utils/messageGrouping); the
            // unread divider always starts a fresh header below it.
            const grouped =
              !showDividerBefore && shouldGroupWithPrevious(prevMessage, message);
            // Key by clientId when present so an optimistic message's row
            // survives the id swap (pending-<uuid> -> real id) on
            // reconciliation without remounting (PR-13 fix round 1, Minor
            // 6) — clientId is preserved through both the ack-first and
            // echo-first reconcile paths (see messageCacheUpdaters.ts) for
            // exactly this reason. Falls back to message.id for every
            // ordinary (non-optimistic) row, unchanged from before.
            // Known one-off: a full refetch rebuilds rows from server data,
            // which never carries clientId, so a previously-optimistic row's
            // key flips clientId → id once (remount) — invisible in practice
            // since the refetch rebuilds the whole list anyway.
            const rowKey = message.clientId ?? message.id;
            // Composite key restarts the CSS flash on re-clicks (highlightSeq).
            const key = isHighlighted
              ? `${rowKey}-hl-${highlightSeq}`
              : rowKey;

            return (
              <div key={key} ref={observeRow} data-message-id={message.id} role="listitem">
                {renderRow(message, {
                  index,
                  grouped,
                  dayShownAbove,
                  showDaySeparator,
                  showUnreadDivider: showDividerBefore,
                  unreadCount,
                  isHighlighted,
                  isRovingFocused: index === effectiveFocusedIndex,
                  onRovingKeyDown: handleRowKeyDown,
                  onRovingFocus: handleRowFocus,
                  listContainerRef,
                })}
                {index === len - 1 && (
                  <div
                    aria-hidden="true"
                    data-testid="typing-indicator-spacer"
                    style={{ height: TYPING_INDICATOR_HEIGHT }}
                  />
                )}
              </div>
            );
          })}
        </VList>
        {newerFailed && !isLoadingNewer && renderLoadFailed?.('bottom', () => retryPage('bottom'))}
        {/* Page-load indicators: a thin bar pinned to the edge the page is
            loading into, absolutely positioned so it takes no layout space
            (an in-flow placeholder would resize the VList mid-scroll). The
            list's aria-busy tells assistive tech instead. */}
        {isLoadingMore && renderLoadingOlder?.()}
        {isLoadingNewer && renderLoadingNewer?.()}
      </div>
    );
  },
);

MessageListCore.displayName = "MessageListCore";

export default MessageListCore;
