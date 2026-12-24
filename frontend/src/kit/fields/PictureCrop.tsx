import { useEffect, useId, useRef, useState, type JSX, type KeyboardEvent, type PointerEvent } from 'react';
import { styled } from '@mui/material/styles';
import { tokens } from '../../theme/generated/tokens';
import { useAnnounce } from '../behaviour/hosts/announce';
import { Button } from '../controls/Button';
import { Slider } from '../controls/Slider';
import { Alert } from '../display/Alert';
import { atMedia, media } from '../layout/breakpoints';
import { Stack } from '../layout/Stack';
import { useCoarsePointer } from '../lists/useCoarsePointer';
import { Sheet } from '../overlays/Sheet';
import { kitTheme } from '../theme/KitProvider';
import { focusRing } from '../theme/states';
import { transientProps } from '../theme/transientProps';
import { Text } from '../typography/Text';
import { CROP_MAX_ZOOM, CROP_SHAPES, cropRect, initialView, outputSize, panBy, zoomAt, type CropView, type PictureShape } from './cropMath';
import { exportPicture } from './exportPicture';
import type { PictureSource } from './openPicture';

/** One arrow press, as a share of the frame; Shift takes five times as far. */
const STEP = 0.02;
const ZOOM_STEP = 0.1;
/** How fast the wheel zooms: per pixel of scroll, and the pixels a "line" of scroll stands for. */
const WHEEL_RATE = 0.0015;
const WHEEL_LINE = 16;

/** A window too low to stack the slider under the frame (a phone held sideways). */
const LOW = atMedia(`(min-width: ${tokens.breakpoint.phone}px) and (not (min-height: ${tokens.breakpoint.phoneHeight}px))`);
/**
 * What the sheet and the page around it take of the window's height, leaving the rest to the frame: the dock, the
 * title and actions rows and the paddings; stacked, the hint and the slider too.
 */
const SHEET_ROOM = tokens.layout.dock + 3 * tokens.control.lg + 2 * tokens.space.xl;
const STACKED_ROOM = SHEET_ROOM + 2 * tokens.control.lg + 2 * tokens.space.lg;
/** The frame's largest side, square, and its smallest height whatever the window. */
const SQUARE_MAX = tokens.layout.threadColumn - tokens.layout.leftColumn / 2;
const FRAME_MIN = 2 * tokens.control.lg;

/** The picture and, under it (beside it in a low window), its hint and slider. */
const Layout = styled('div')({
  display: 'flex',
  flexDirection: 'column',
  gap: `${tokens.space.sm}px`,
  [LOW]: {
    flexDirection: 'row',
    alignItems: 'center',
    gap: `${tokens.space.lg}px`,
    '& > *': { flex: '2 1 0', minWidth: 0 },
    '& > :first-of-type': { flex: '3 1 0' },
  },
});

const Stage = styled('div')(({ theme }) => {
  const { palette } = kitTheme(theme);
  return {
    display: 'flex',
    justifyContent: 'center',
    padding: `${tokens.space.lg}px`,
    [atMedia(media.phone)]: { padding: `${tokens.space.sm}px` },
    borderRadius: `${tokens.radius.card}px`,
    overflow: 'hidden',
    background: palette.fill,
    // The drag and the pinch are ours, not the page's scroll and zoom.
    touchAction: 'none',
    userSelect: 'none',
    cursor: 'grab',
    outline: 'none',
    '&:active': { cursor: 'grabbing' },
    '&:focus-visible': focusRing(palette),
  };
});

/** The frame's widest: its own cap, and the width its ratio gives the height left over. */
const frameWidth = (ratio: number, room: number): string =>
  `min(${ratio === 1 ? `${SQUARE_MAX}px` : '100%'}, calc(max(${FRAME_MIN}px, 100dvh - ${room}px) * ${ratio}))`;

const Frame = styled('div', { shouldForwardProp: transientProps })<{ $ratio: number }>(({ $ratio }) => ({
  position: 'relative',
  width: '100%',
  // Capped by the window's height too, so the whole frame and what goes with it show without scrolling.
  maxWidth: frameWidth($ratio, STACKED_ROOM),
  [LOW]: { maxWidth: frameWidth($ratio, SHEET_ROOM) },
  aspectRatio: `${$ratio}`,
}));

const Picture = styled('img')({
  position: 'absolute',
  display: 'block',
  maxWidth: 'none',
  pointerEvents: 'none',
});

/** The frame's edge, with everything outside it dimmed. */
const Mask = styled('div', { shouldForwardProp: transientProps })<{ $shape: PictureShape }>(({ theme, $shape }) => {
  const { palette } = kitTheme(theme);
  return {
    position: 'absolute',
    inset: 0,
    borderRadius: $shape === 'round' ? '50%' : `${tokens.radius.card}px`,
    border: `${tokens.border.hairline}px solid ${palette.text}`,
    boxShadow: `0 0 0 100vmax ${palette.scrim}`,
    pointerEvents: 'none',
  };
});

export interface PictureCropProps {
  open: boolean;
  /** The picture being cropped; kept while the sheet closes. */
  source: PictureSource;
  shape: PictureShape;
  /** What it is: the sheet is "Edit `noun`". */
  noun: string;
  onApply(file: File): void;
  onCancel(): void;
  onExited(): void;
}

/** Focuses the picture as the sheet opens, so the arrows work at once. */
function useFocusOnOpen() {
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => ref.current?.focus(), []);
  return ref;
}

interface EditorProps {
  source: PictureSource;
  shape: PictureShape;
  noun: string;
  view: CropView;
  onView(next: (view: CropView) => CropView): void;
}

function Editor({ source, shape, noun, view, onView }: EditorProps): JSX.Element {
  const { ratio } = CROP_SHAPES[shape];
  const stage = useFocusOnOpen();
  const frame = useRef<HTMLDivElement>(null);
  const pointers = useRef(new Map<number, { x: number; y: number }>());
  const announce = useAnnounce();
  const hintId = useId();
  const rect = cropRect(source, ratio, view);
  const percent = Math.round(view.zoom * 100);
  const touch = useCoarsePointer();

  /** A point of the page as shares of the frame. */
  const within = (x: number, y: number) => {
    const box = frame.current!.getBoundingClientRect();
    return { fx: (x - box.left) / box.width, fy: (y - box.top) / box.height, width: box.width, height: box.height };
  };

  // A native listener: React's `onWheel` is passive, so it can't stop the sheet scrolling.
  const wheel = useRef<(event: WheelEvent) => void>(() => undefined);
  useEffect(() => {
    wheel.current = (event) => {
      event.preventDefault();
      const delta = event.deltaMode === 1 ? event.deltaY * WHEEL_LINE : event.deltaY;
      const { fx, fy } = within(event.clientX, event.clientY);
      onView((current) => zoomAt(source, ratio, current, current.zoom * Math.exp(-delta * WHEEL_RATE), fx, fy));
    };
  });
  useEffect(() => {
    const node = stage.current!;
    const listener = (event: WheelEvent) => wheel.current(event);
    node.addEventListener('wheel', listener, { passive: false });
    return () => node.removeEventListener('wheel', listener);
  }, [stage]);

  const down = (event: PointerEvent<HTMLDivElement>) => {
    if (event.button !== 0) return;
    event.currentTarget.setPointerCapture(event.pointerId);
    pointers.current.set(event.pointerId, { x: event.clientX, y: event.clientY });
  };
  const move = (event: PointerEvent<HTMLDivElement>) => {
    const previous = pointers.current.get(event.pointerId);
    if (!previous) return;
    const next = { x: event.clientX, y: event.clientY };
    const other = [...pointers.current].find(([id]) => id !== event.pointerId)?.[1];
    pointers.current.set(event.pointerId, next);
    if (!other) {
      const { width, height } = within(next.x, next.y);
      onView((current) => panBy(source, ratio, current, (next.x - previous.x) / width, (next.y - previous.y) / height));
      return;
    }
    // Pinch: the spread of the two fingers zooms about their middle, and the middle's own movement pans.
    const spread = (a: { x: number; y: number }) => Math.hypot(a.x - other.x, a.y - other.y);
    const from = spread(previous);
    if (from === 0) return;
    const factor = spread(next) / from;
    const middle = within((next.x + other.x) / 2, (next.y + other.y) / 2);
    const dx = (next.x - previous.x) / 2 / middle.width;
    const dy = (next.y - previous.y) / 2 / middle.height;
    onView((current) =>
      zoomAt(source, ratio, panBy(source, ratio, current, dx, dy), current.zoom * factor, middle.fx, middle.fy),
    );
  };
  const up = (event: PointerEvent<HTMLDivElement>) => pointers.current.delete(event.pointerId);

  /** Where the frame is along one side of the picture, in words. */
  const placeOf = (at: number, room: number, [start, end, axis]: [string, string, string]) => {
    if (room < 0.5) return `The picture can't move ${axis}`;
    if (at < 0.5) return `${start} edge of the picture`;
    if (at > room - 0.5) return `${end} edge of the picture`;
    return `${Math.round((at / room) * 100)}% from the ${start.toLowerCase()}`;
  };
  const moveBy = (dx: number, dy: number) => {
    const next = panBy(source, ratio, view, dx, dy);
    onView(() => next);
    const { x, y, width, height } = cropRect(source, ratio, next);
    announce(
      dx !== 0
        ? placeOf(x, source.width - width, ['Left', 'Right', 'sideways'])
        : placeOf(y, source.height - height, ['Top', 'Bottom', 'up or down']),
    );
  };

  const zoomTo = (zoom: number) => {
    const next = zoomAt(source, ratio, view, zoom);
    onView(() => next);
    announce(`Zoom ${Math.round(next.zoom * 100)}%`);
  };
  const key = (event: KeyboardEvent) => {
    if (event.ctrlKey || event.metaKey || event.altKey) return;
    const step = event.shiftKey ? STEP * 5 : STEP;
    const moves: Record<string, [number, number]> = {
      ArrowLeft: [-step, 0],
      ArrowRight: [step, 0],
      ArrowUp: [0, -step],
      ArrowDown: [0, step],
    };
    if (moves[event.key]) moveBy(...moves[event.key]);
    else if (event.key === '+' || event.key === '=') zoomTo(view.zoom + ZOOM_STEP);
    else if (event.key === '-' || event.key === '_') zoomTo(view.zoom - ZOOM_STEP);
    else return;
    event.preventDefault();
  };

  return (
    <Layout>
      <Stage
        ref={stage}
        // Its keys are its own: a screen reader passes the arrows through.
        role="application"
        aria-label={`Position of the ${noun}`}
        aria-describedby={hintId}
        tabIndex={0}
        onKeyDown={key}
        onPointerDown={down}
        onPointerMove={move}
        onPointerUp={up}
        onPointerCancel={up}
        onLostPointerCapture={up}
      >
        <Frame ref={frame} $ratio={ratio} data-testid="crop-frame">
          <Picture
            src={source.url}
            alt=""
            draggable={false}
            style={{
              width: `${(source.width / rect.width) * 100}%`,
              height: `${(source.height / rect.height) * 100}%`,
              left: `${(-rect.x / rect.width) * 100}%`,
              top: `${(-rect.y / rect.height) * 100}%`,
            }}
          />
          <Mask $shape={shape} />
        </Frame>
      </Stage>
      <Stack gap="sm">
        <div id={hintId}>
          <Text tone="secondary">
            {touch ? 'Drag to move, pinch or use the slider to zoom.' : 'Move: drag or arrow keys. Zoom: slider, wheel or +/\u2212.'}
          </Text>
        </div>
        <Slider
          label="Zoom"
          min={100}
          max={CROP_MAX_ZOOM * 100}
          step={5}
          value={percent}
          formatValue={(value) => `${value}%`}
          onChange={(value) => onView((current) => zoomAt(source, ratio, current, value / 100))}
        />
      </Stack>
    </Layout>
  );
}

/**
 * The crop step of a `PictureField`, as Discord's: the picture under a frame in the shape it will show in, moved by
 * drag or arrows, zoomed by the slider, the wheel, a pinch or + and -. Apply saves what is inside the frame.
 */
export function PictureCrop({ open, source, shape, noun, onApply, onCancel, onExited }: PictureCropProps): JSX.Element {
  const [view, setView] = useState(() => initialView(source));
  const [saving, setSaving] = useState(false);
  const [failed, setFailed] = useState(false);
  const live = useRef(open);
  useEffect(() => {
    live.current = open;
    return () => {
      live.current = false;
    };
  }, [open]);

  const apply = async () => {
    const { ratio, maxWidth } = CROP_SHAPES[shape];
    const rect = cropRect(source, ratio, view);
    setSaving(true);
    setFailed(false);
    try {
      const file = await exportPicture(source, rect, outputSize(rect.width, ratio, maxWidth));
      // Cancelled while it was saving: nothing to hand over.
      if (live.current) onApply(file);
    } catch {
      setFailed(true);
    } finally {
      setSaving(false);
    }
  };

  return (
    <Sheet
      open={open}
      onClose={onCancel}
      onExited={onExited}
      title={`Edit ${noun}`}
      inlineActions
      actions={
        <>
          <Button variant="ghost" onClick={() => setView(initialView(source))}>
            Reset
          </Button>
          <Button variant="ghost" onClick={onCancel}>
            Cancel
          </Button>
          <Button variant="primary" loading={saving} onClick={() => void apply()}>
            Apply
          </Button>
        </>
      }
    >
      <Stack gap="md">
        {failed && <Alert severity="danger">Couldn&apos;t prepare the picture. Try again.</Alert>}
        <Editor source={source} shape={shape} noun={noun} view={view} onView={setView} />
      </Stack>
    </Sheet>
  );
}
