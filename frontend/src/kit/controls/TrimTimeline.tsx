/**
 * The trim timeline: a ruler over one track with a start handle (positive) and an end handle (danger), the
 * selection between them, then Start, Duration and End. The web side of the desktop client's `TrimTimeline`.
 *
 * A press on a handle drags it. A press elsewhere seeks (`onSeek`) or, without it, moves the nearer handle there.
 * The handles are sliders: arrows move 1 s (Shift or Page: 10 s), Home and End go as far as the handle can.
 */
import { useLayoutEffect, useRef, useState, type JSX, type KeyboardEvent, type PointerEvent } from 'react';
import { alpha, styled } from '@mui/material/styles';
import { tokens } from '../../theme/generated/tokens';
import { kitTheme } from '../theme/KitProvider';
import { focusRing } from '../theme/states';
import { useWidthRange } from '../layout/breakpoints';
import { Text } from '../typography/Text';
import { handleAt, moveHandle, nearestHandle, rulerMarks, type TrimHandle } from './trimMath';

export interface TrimTimelineProps {
  /** The buffer's length in whole seconds. */
  max: number;
  start: number;
  end: number;
  onStartChange: (seconds: number) => void;
  onEndChange: (seconds: number) => void;
  /** A press away from the handles seeks the preview. Without it the press moves the nearer handle. */
  onSeek?: (seconds: number) => void;
  /** The preview's position, drawn as a line. */
  playhead?: number;
  /** A time as words: the ruler, the times row and each handle's `aria-valuetext`. */
  formatValue: (seconds: number) => string;
  /** A line under the times. */
  hint?: string;
}

const STEP = 1;
const BIG_STEP = 10;
const HANDLE_WIDTH = tokens.space.md;
/** The least room a ruler label gets, so neighbours never touch: "10:00" and a gap. */
const MARK_SPACE = tokens.space['3xl'];
/** Room at each side for the ruler's end labels and half a touch target. */
const GUTTER = tokens.space.xl;

const Root = styled('div')({ display: 'flex', flexDirection: 'column', width: '100%', minWidth: 0 });

const Ruler = styled('div')(({ theme }) => ({
  position: 'relative',
  height: `${tokens.text.small.line}px`,
  margin: `0 ${GUTTER}px ${tokens.space.xs}px`,
  color: kitTheme(theme).palette.textSecondary,
}));

const Mark = styled('span')({ position: 'absolute', top: 0, transform: 'translateX(-50%)', whiteSpace: 'nowrap' });

const PressArea = styled('div')({
  padding: `0 ${GUTTER}px`,
  cursor: 'pointer',
  // A drag along the track must not scroll the page or the sheet
  touchAction: 'none',
  userSelect: 'none',
});

const Track = styled('div')<{ $phone: boolean }>(({ theme, $phone }) => {
  const { palette } = kitTheme(theme);
  return {
    position: 'relative',
    boxSizing: 'border-box',
    height: `${($phone ? tokens.control.lg : tokens.control.md) * 2}px`,
    borderRadius: `${tokens.radius.md}px`,
    border: `${tokens.border.hairline}px solid ${palette.hairline}`,
    background: alpha(palette.text, tokens.state.pressed),
  };
});

const Outside = styled('div')(({ theme }) => ({
  position: 'absolute',
  top: 0,
  bottom: 0,
  // Toward the ground in both themes; the dialog's scrim is far too heavy on a light one
  background: alpha(kitTheme(theme).palette.ground, tokens.state.disabled),
  borderRadius: 'inherit',
}));

const Selection = styled('div')(({ theme }) => {
  const { accent } = kitTheme(theme).palette;
  const edge = `${tokens.border.selected}px solid ${accent}`;
  return {
    position: 'absolute',
    top: 0,
    bottom: 0,
    boxSizing: 'border-box',
    background: alpha(accent, tokens.state.pressedOnFill),
    borderTop: edge,
    borderBottom: edge,
  };
});

const Playhead = styled('div')(({ theme }) => ({
  position: 'absolute',
  top: `${-tokens.space.xs}px`,
  bottom: `${-tokens.space.xs}px`,
  width: `${tokens.border.selected}px`,
  marginLeft: `${-tokens.border.selected / 2}px`,
  background: kitTheme(theme).palette.text,
}));

const Handle = styled('div')<{ $handle: TrimHandle; $phone: boolean }>(({ theme, $handle, $phone }) => {
  const { palette } = kitTheme(theme);
  return {
    position: 'absolute',
    top: 0,
    bottom: 0,
    width: `${HANDLE_WIDTH}px`,
    marginLeft: `${-HANDLE_WIDTH / 2}px`,
    display: 'flex',
    alignItems: 'center',
    justifyContent: 'center',
    borderRadius: `${tokens.radius.sm}px`,
    background: $handle === 'start' ? palette.positive : palette.danger,
    cursor: 'ew-resize',
    outline: 'none',
    '&:focus-visible': focusRing(palette),
    '&::after': {
      content: '""',
      width: `${tokens.space['2xs']}px`,
      height: `${$phone ? tokens.control.lg : tokens.control.md}px`,
      borderRadius: `${tokens.radius.full}px`,
      background: palette.surface,
    },
  };
});

const Times = styled('div')({
  display: 'flex',
  flexWrap: 'wrap',
  justifyContent: 'space-between',
  alignItems: 'center',
  gap: `${tokens.space.sm}px`,
  marginTop: `${tokens.space.md}px`,
  fontVariantNumeric: 'tabular-nums',
});

const Hint = styled('div')({ marginTop: `${tokens.space.sm}px` });

const percent = (fraction: number) => `${fraction * 100}%`;

export function TrimTimeline({
  max,
  start,
  end,
  onStartChange,
  onEndChange,
  onSeek,
  playhead,
  formatValue,
  hint,
}: TrimTimelineProps): JSX.Element {
  const phone = useWidthRange() === 'phone';
  const trackRef = useRef<HTMLDivElement>(null);
  // How many labels the ruler has room for; 0 until it is measured (and where nothing is laid out)
  const rulerRef = useRef<HTMLDivElement>(null);
  const [room, setRoom] = useState(0);
  useLayoutEffect(() => {
    const ruler = rulerRef.current;
    if (!ruler) return;
    const measureRoom = () => setRoom(Math.floor(ruler.getBoundingClientRect().width / MARK_SPACE));
    measureRoom();
    if (typeof ResizeObserver === 'undefined') return;
    const observer = new ResizeObserver(measureRoom);
    observer.observe(ruler);
    return () => observer.disconnect();
  }, []);
  const most = Math.min(phone ? 5 : 13, room || Infinity);
  const handles = useRef<Record<TrimHandle, HTMLDivElement | null>>({ start: null, end: null });
  // The handle last pressed or focused: a seek leaves the keys on it
  const keyed = useRef<TrimHandle>('end');
  // `offset`: how far from the handle's centre it was grabbed, so it does not jump
  const drag = useRef<{ pointer: number; handle: TrimHandle; offset: number } | null>(null);
  const values = { max, start, end };
  const span = Math.max(max, 1);

  const set = (handle: TrimHandle, seconds: number) => {
    const next = moveHandle(values, handle, seconds);
    if (next === (handle === 'start' ? start : end)) return;
    (handle === 'start' ? onStartChange : onEndChange)(next);
  };

  const measure = (clientX: number) => {
    const box = trackRef.current!.getBoundingClientRect();
    return { x: clientX - box.left, width: box.width };
  };
  const secondsAt = (x: number, width: number) => Math.min(1, Math.max(0, width > 0 ? x / width : 0)) * max;

  const onPointerDown = (event: PointerEvent<HTMLDivElement>) => {
    if (event.button !== 0 || drag.current) return;
    event.preventDefault();
    const { x, width } = measure(event.clientX);
    const reach = event.pointerType === 'mouse' ? tokens.space.md : tokens.layout.touchTarget / 2;
    let handle = handleAt(values, x, width, reach);
    let offset = 0;
    if (handle) {
      offset = x - ((handle === 'start' ? start : end) / span) * width;
    } else if (onSeek) {
      handles.current[keyed.current]?.focus({ preventScroll: true });
      onSeek(secondsAt(x, width));
      return;
    } else {
      handle = nearestHandle(values, secondsAt(x, width));
      set(handle, Math.round(secondsAt(x, width)));
    }
    drag.current = { pointer: event.pointerId, handle, offset };
    event.currentTarget.setPointerCapture?.(event.pointerId);
    handles.current[handle]?.focus({ preventScroll: true });
  };

  const onPointerMove = (event: PointerEvent<HTMLDivElement>) => {
    const held = drag.current;
    if (!held || held.pointer !== event.pointerId) return;
    const { x, width } = measure(event.clientX);
    set(held.handle, Math.round(secondsAt(x - held.offset, width)));
  };

  const release = (event: PointerEvent<HTMLDivElement>) => {
    if (drag.current?.pointer === event.pointerId) drag.current = null;
  };

  const onKeyDown = (handle: TrimHandle) => (event: KeyboardEvent<HTMLDivElement>) => {
    const at = handle === 'start' ? start : end;
    const step = event.shiftKey ? BIG_STEP : STEP;
    const to = {
      ArrowLeft: at - step,
      ArrowDown: at - step,
      ArrowRight: at + step,
      ArrowUp: at + step,
      PageDown: at - BIG_STEP,
      PageUp: at + BIG_STEP,
      Home: 0,
      End: max,
    }[event.key];
    if (to === undefined) return;
    event.preventDefault();
    event.stopPropagation();
    set(handle, to);
  };

  const slider = (handle: TrimHandle) => {
    const at = handle === 'start' ? start : end;
    return (
      <Handle
        ref={(element) => {
          handles.current[handle] = element;
        }}
        role="slider"
        tabIndex={0}
        aria-label={handle === 'start' ? 'Trim start time' : 'Trim end time'}
        aria-orientation="horizontal"
        aria-valuemin={moveHandle(values, handle, 0)}
        aria-valuemax={moveHandle(values, handle, max)}
        aria-valuenow={at}
        aria-valuetext={formatValue(at)}
        onFocus={() => {
          keyed.current = handle;
        }}
        onKeyDown={onKeyDown(handle)}
        $handle={handle}
        $phone={phone}
        style={{ left: percent(at / span) }}
      />
    );
  };

  return (
    <Root>
      <Ruler ref={rulerRef} aria-hidden="true" data-testid="trim-ruler">
        {rulerMarks(max, most).map((mark) => (
          <Mark key={mark} style={{ left: percent(mark / span) }}>
            <Text variant="small" tone="secondary">
              {formatValue(mark)}
            </Text>
          </Mark>
        ))}
      </Ruler>
      <PressArea
        data-testid="trim-press-area"
        onPointerDown={onPointerDown}
        onPointerMove={onPointerMove}
        onPointerUp={release}
        onPointerCancel={release}
        onLostPointerCapture={release}
      >
        <Track ref={trackRef} $phone={phone} data-testid="trim-track">
          <Outside style={{ left: 0, width: percent(start / span) }} />
          <Outside style={{ right: 0, width: percent(1 - end / span) }} />
          <Selection data-testid="trim-selection" style={{ left: percent(start / span), width: percent((end - start) / span) }} />
          {playhead !== undefined && (
            <Playhead data-testid="trim-playhead" style={{ left: percent(Math.min(1, Math.max(0, playhead / span))) }} />
          )}
          {slider('start')}
          {slider('end')}
        </Track>
      </PressArea>
      <Times>
        <Text tone="positive">{`Start: ${formatValue(start)}`}</Text>
        <Text variant="bodyStrong">{`Duration: ${formatValue(end - start)}`}</Text>
        <Text tone="danger">{`End: ${formatValue(end)}`}</Text>
      </Times>
      {hint !== undefined && (
        <Hint>
          <Text variant="meta" tone="secondary" as="p">
            {hint}
          </Text>
        </Hint>
      )}
    </Root>
  );
}
