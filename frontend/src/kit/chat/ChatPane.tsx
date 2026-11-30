import { useRef, useState, type DragEventHandler, type RefObject, type JSX, type KeyboardEvent, type PointerEvent, type ReactNode } from 'react';
import { styled } from '@mui/material/styles';
import { tokens } from '../../theme/generated/tokens';
import { visuallyHidden } from '../theme/a11y';
import { kitTheme } from '../theme/KitProvider';
import { transientProps } from '../theme/transientProps';
import { CALL_RATIO_DEFAULT, CALL_RATIO_MAX, CALL_RATIO_MIN, CALL_RATIO_STEP, clampCallRatio } from './callRatio';

export type ChatPaneCallSize = 'split' | 'full' | 'hidden';

/** The drag-and-drop handlers of a drop zone over the whole conversation (the shared `useDropZone`'s). */
export interface ChatPaneDropZone {
  onDragEnter: DragEventHandler<HTMLElement>;
  onDragOver: DragEventHandler<HTMLElement>;
  onDragLeave: DragEventHandler<HTMLElement>;
  onDrop: DragEventHandler<HTMLElement>;
}

export interface ChatPaneProps {
  /** The conversation's header: Back, its name, its buttons. Stays at the top. */
  header?: ReactNode;
  /** The message list. Fills what is left, and scrolls inside itself. */
  list?: ReactNode;
  /**
   * Shown in the list region in place of the list, centred with room around it: what the conversation is while it
   * has no list to show (skeleton rows, an empty channel, no access, an error with Try again).
   */
  state?: ReactNode;
  /** The typing line, floating at the bottom of the list region over the space the list keeps for it. */
  typing?: ReactNode;
  /** A `JumpToLatest`, floating over the bottom of the list region. */
  jump?: ReactNode;
  /** New messages the reader cannot see, said politely ("2 new messages from aiko"). Never shown. */
  announcement?: string;
  /** The composer, under the list. */
  composer?: ReactNode;
  /**
   * A second conversation over this one, filling the pane (a thread over its channel): usually its own `ChatPane`.
   * This one stays mounted underneath, so its scroll position, its list and its composer's draft are kept, but it is
   * hidden and inert: nothing in it can be seen, focused, clicked or announced until the cover goes.
   */
  cover?: ReactNode;
  /**
   * Files dropped anywhere on the conversation go to its composer: the drop zone's handlers (the composer's
   * `dropTarget` shows the drop look). Not on a covered pane: the cover has its own.
   */
  dropZone?: ChatPaneDropZone;
  /**
   * A call at the top of the conversation, under the header (a DM call). Shown as `callSize` says; without it the
   * pane is exactly the conversation.
   */
  call?: ReactNode;
  /**
   * `split` (default): the call above the list with a draggable separator between them. `full`: the call fills the
   * pane under the header, and the list and composer stay mounted, hidden and inert. `hidden`: nothing of the call
   * is shown (it stays mounted, so its state is kept); the screen shows its own strip.
   */
  callSize?: ChatPaneCallSize;
  /** The call's share of the height below the header in `split`, held between 0.25 and 0.75. Default 0.5. */
  callRatio?: number;
  /** The separator moved (a drag or the arrow keys): the new ratio, already clamped. Saving it is the caller's job. */
  onCallRatio?(ratio: number): void;
}

const Root = styled('div')({
  position: 'relative',
  height: '100%',
  minHeight: 0,
  minWidth: 0,
  overflow: 'hidden',
});

/** The conversation itself; under a cover it keeps its layout (and scroll) but is not seen. */
const Base = styled('div')({
  display: 'flex',
  flexDirection: 'column',
  height: '100%',
  minHeight: 0,
  minWidth: 0,
  '&[inert]': { visibility: 'hidden' },
});

const Cover = styled('div')({
  position: 'absolute',
  inset: 0,
  display: 'flex',
  flexDirection: 'column',
  minHeight: 0,
  minWidth: 0,
});

/** Everything under the header: where the call, the separator and the conversation share the height. */
const Below = styled('div', { shouldForwardProp: transientProps })<{ $rows?: string }>(({ $rows }) => ({
  position: 'relative',
  flex: '1 1 auto',
  minHeight: 0,
  minWidth: 0,
  display: 'flex',
  flexDirection: 'column',
  ...($rows !== undefined && { display: 'grid', gridTemplateRows: $rows, gridTemplateColumns: 'minmax(0, 1fr)' }),
}));

/** The conversation (list region and composer); under a full call it keeps its layout and scroll but is not seen. */
const Conversation = styled('div')({
  display: 'flex',
  flexDirection: 'column',
  minHeight: 0,
  minWidth: 0,
  flex: '1 1 auto',
  '&[inert]': { visibility: 'hidden' },
});

const CallBox = styled('div', { shouldForwardProp: transientProps })<{ $full: boolean }>(({ $full }) => ({
  minHeight: 0,
  minWidth: 0,
  display: 'flex',
  flexDirection: 'column',
  overflow: 'hidden',
  // A full call covers the conversation, which keeps its layout (and scroll) underneath.
  ...($full && { position: 'absolute', inset: 0 }),
  '&[hidden]': { display: 'none' },
}));

/** The hit area of the separator (a finger can find it); the visible line is a hairline through its middle. */
const SEPARATOR_HIT = 16;

const Separator = styled('div')(({ theme }) => {
  const { palette } = kitTheme(theme);
  return {
    position: 'relative',
    height: `${SEPARATOR_HIT}px`,
    cursor: 'row-resize',
    touchAction: 'none',
    outline: 'none',
    // The hairline, and a short grip over it that shows where to take hold.
    '&::before': {
      content: '""',
      position: 'absolute',
      insetInline: 0,
      top: '50%',
      height: `${tokens.border.hairline}px`,
      background: palette.hairline,
    },
    '&::after': {
      content: '""',
      position: 'absolute',
      left: '50%',
      top: '50%',
      width: '40px',
      height: '4px',
      transform: 'translate(-50%, -50%)',
      borderRadius: `${tokens.radius.full}px`,
      background: palette.textDim,
    },
    '@media (hover: hover)': { '&:hover::after': { background: palette.textSecondary } },
    '&[data-dragging]::after': { background: palette.accent },
    // The ring sits on the grip's own line, inside the hit area, so no neighbour clips it.
    '&:focus-visible::after': { background: palette.accent, boxShadow: `0 0 0 2px ${palette.focus}` },
    '&:focus-visible': { outline: 'none' },
  };
});

const Fixed = styled('div')({ flex: '0 0 auto', minWidth: 0 });

/** The header row: the island has no padding of its own, so the header brings the kit's. */
const Head = styled('div')({ flex: '0 0 auto', minWidth: 0, padding: `${tokens.space.sm}px ${tokens.space.sm}px ${tokens.space.xs}px` });

/** The list region: the positioned container the floating parts place themselves in. */
const ListRegion = styled('div')({
  position: 'relative',
  flex: '1 1 auto',
  minHeight: 0,
  minWidth: 0,
  display: 'flex',
  flexDirection: 'column',
});

const State = styled('div')({
  flex: '1 1 auto',
  minHeight: 0,
  overflowY: 'auto',
  display: 'flex',
  flexDirection: 'column',
  justifyContent: 'center',
  padding: `${tokens.space.lg}px`,
});

const Typing = styled('div')({
  position: 'absolute',
  insetInline: 0,
  bottom: 0,
  pointerEvents: 'none',
});

const Live = styled('div')({ ...visuallyHidden });

/**
 * The call's separator: draggable with a pointer, and Up/Down move it in 5% steps (Home and End to the limits).
 * `ratio` is the call's share of `area`, the box it divides.
 */
function CallSeparator({
  ratio,
  area,
  onChange,
}: {
  ratio: number;
  area: RefObject<HTMLDivElement | null>;
  onChange(ratio: number): void;
}): JSX.Element {
  const [dragging, setDragging] = useState(false);
  const move = (event: PointerEvent<HTMLDivElement>) => {
    const box = area.current?.getBoundingClientRect();
    if (!box || box.height <= 0) return;
    onChange(clampCallRatio((event.clientY - box.top) / box.height));
  };
  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    const next =
      event.key === 'ArrowUp'
        ? ratio - CALL_RATIO_STEP
        : event.key === 'ArrowDown'
          ? ratio + CALL_RATIO_STEP
          : event.key === 'Home'
            ? CALL_RATIO_MIN
            : event.key === 'End'
              ? CALL_RATIO_MAX
              : null;
    if (next === null) return;
    event.preventDefault();
    onChange(clampCallRatio(Math.round(next * 100) / 100));
  };
  return (
    <Separator
      role="separator"
      aria-orientation="horizontal"
      aria-label="Resize the call"
      aria-valuemin={Math.round(CALL_RATIO_MIN * 100)}
      aria-valuemax={Math.round(CALL_RATIO_MAX * 100)}
      aria-valuenow={Math.round(ratio * 100)}
      aria-valuetext={`The call takes ${Math.round(ratio * 100)}% of the height`}
      tabIndex={0}
      data-dragging={dragging || undefined}
      data-testid="chat-pane-call-separator"
      onKeyDown={onKeyDown}
      onPointerDown={(event) => {
        if (event.button !== 0) return;
        event.currentTarget.setPointerCapture(event.pointerId);
        setDragging(true);
        event.preventDefault();
      }}
      onPointerMove={(event) => {
        if (dragging) move(event);
      }}
      onPointerUp={(event) => {
        if (event.currentTarget.hasPointerCapture(event.pointerId)) event.currentTarget.releasePointerCapture(event.pointerId);
        setDragging(false);
      }}
      onPointerCancel={() => setDragging(false)}
      onLostPointerCapture={() => setDragging(false)}
    />
  );
}

/**
 * A conversation inside the centre island: header, the message list with its floating typing line and Jump to
 * latest, the composer. It owns the placement of the floating parts, so a screen never positions anything itself.
 * The list region gets the room the header and the composer leave; only the list scrolls. A `cover` (a thread)
 * fills the pane over the conversation, which stays mounted, hidden and inert underneath.
 */
export function ChatPane({
  header,
  list,
  state,
  typing,
  jump,
  announcement,
  composer,
  cover,
  dropZone,
  call,
  callSize = 'split',
  callRatio,
  onCallRatio,
}: ChatPaneProps): JSX.Element {
  const covered = cover !== undefined;
  const drop = covered ? undefined : dropZone;
  const area = useRef<HTMLDivElement>(null);
  // The ratio follows the caller's; between its updates a drag shows at once, so the caller may be slow to save it.
  const [held, setHeld] = useState(callRatio);
  const [seen, setSeen] = useState(callRatio);
  if (callRatio !== seen) {
    setSeen(callRatio);
    setHeld(callRatio);
  }
  const ratio = clampCallRatio(held ?? CALL_RATIO_DEFAULT);
  const hasCall = call !== undefined;
  const split = hasCall && callSize === 'split';
  const full = hasCall && callSize === 'full';
  const change = (next: number) => {
    setHeld(next);
    onCallRatio?.(next);
  };
  // Thousandths, so the two tracks keep their proportion whatever the pane's height (fr sums under 1 would not fill).
  const rows = split ? `minmax(0, ${Math.round(ratio * 1000)}fr) auto minmax(0, ${Math.round((1 - ratio) * 1000)}fr)` : undefined;
  const conversation = (
    <Conversation inert={full || undefined} data-chat-pane-call-covered={full || undefined}>
      <ListRegion>
        {state !== undefined ? <State>{state}</State> : list}
        {typing !== undefined && <Typing>{typing}</Typing>}
        {jump}
        <Live role="status" aria-live="polite" aria-atomic="true">
          {covered || full ? '' : (announcement ?? '')}
        </Live>
      </ListRegion>
      {composer !== undefined && <Fixed>{composer}</Fixed>}
    </Conversation>
  );
  return (
    <Root>
      <Base
        inert={covered || undefined}
        data-chat-pane-covered={covered || undefined}
        data-chat-pane-drop={drop !== undefined || undefined}
        onDragEnter={drop?.onDragEnter}
        onDragOver={drop?.onDragOver}
        onDragLeave={drop?.onDragLeave}
        onDrop={drop?.onDrop}
      >
        {header !== undefined && <Head>{header}</Head>}
        <Below ref={area} $rows={rows}>
          {/* One box for every size, so the call is never remounted when the size changes. */}
          {hasCall && (
            <CallBox
              hidden={callSize === 'hidden'}
              inert={callSize === 'hidden' || undefined}
              data-chat-pane-call={callSize}
              data-testid="chat-pane-call"
              $full={full}
            >
              {call}
            </CallBox>
          )}
          {split && <CallSeparator ratio={ratio} area={area} onChange={change} />}
          {conversation}
        </Below>
      </Base>
      {covered && <Cover>{cover}</Cover>}
    </Root>
  );
}
