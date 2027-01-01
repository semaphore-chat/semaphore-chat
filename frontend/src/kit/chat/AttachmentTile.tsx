import { useCallback, useLayoutEffect, useRef, useState, type JSX } from 'react';
import { styled } from '@mui/material/styles';
import { tokens } from '../../theme/generated/tokens';
import { kitTheme } from '../theme/KitProvider';
import { mix } from '../theme/mix';
import { focusRing } from '../theme/states';
import { standOutFill, tintBase, useSurface, type Surface } from '../theme/onSurface';
import { transientProps } from '../theme/transientProps';
import { Icon } from '../display/Icon';
import { Spinner } from '../display/Spinner';
import { CONTROLS_HEIGHT, MediaLoading, MediaStatus } from '../display/MediaLoading';
import { useVideoWait } from '../display/videoWait';
import { LinearProgress } from '../display/LinearProgress';
import { Button } from '../controls/Button';
import { IconButton } from '../controls/IconButton';
import { stripBidi } from './messageSegments';
import { useRowTabIndex } from './rowTabScope';
import { IMAGE_MAX, IMAGE_MIN_SIDE, imageBox } from './attachmentBox';

export interface AttachmentTileProps {
  /**
   * `image`: a picture, drawn in a box of its known size. `video`: the same box with its still and Play; it plays in
   * place. `audio`: a row with Play; it plays in place. `file`: a row with the file's name and size.
   */
  kind: 'image' | 'video' | 'audio' | 'file';
  /** The file's name. Read, and shown on a file (and on an image that cannot be drawn). */
  name: string;
  /** The size, written for people ("2.4 MB"). */
  detail?: string;
  /**
   * The picture to draw (a preview of an image). Until it is known the box shows a quiet fill. On a `file` it is a
   * small thumbnail in place of the paperclip (a queued picture in the composer's tray). On a `video` or `audio` it is
   * the address to play: given (after `onOpen` asked for it), the tile becomes the player and starts.
   */
  src?: string;
  /** A video's still, drawn under Play until it plays. */
  poster?: string;
  /**
   * The picture comes from another site (a GIF someone linked): it loads without a Referer. The site still learns
   * that the picture was loaded, and from where.
   */
  remote?: boolean;
  /** The picture could not be drawn (the tile then shows the name): a screen may draw something else instead. */
  onLoadError?: () => void;
  /**
   * The playing audio failed (its address may need renewing): `true` once it can be read again, and the player reloads
   * it where it was. `false`, or a second failure with nothing played in between, is `onLoadError`.
   */
  onPlayError?: () => Promise<boolean>;
  /** The image's own width and height in pixels: the box is sized from them before the picture arrives. */
  width?: number | null;
  height?: number | null;
  /** A `video` takes its container's whole width at 16:9 (a card of its own), not the message box. */
  fill?: boolean;
  /**
   * Opens the image (the screen's viewer), asks for a video's or audio's address to play (then give `src`), or
   * downloads the file. Without it the tile is not pressable (a queued file).
   */
  onOpen?: () => void;
  /**
   * Words in place of what the tile would show (it loads, it failed, it has to be asked for), in the same box: a
   * picture or video keeps its size, a row its two lines. Pressing is `onOpen`; without it nothing can be pressed.
   */
  note?: string;
  /** With `note`: what pressing does ("Try again"). */
  action?: string;
  /** The open, the download or the address to play is on its way: busy, presses ignored. */
  busy?: boolean;
  /** Shows a Remove button beside the tile ("Remove notes.txt"): a queued file, or an upload to cancel. */
  onRemove?: () => void;
  /** The upload is this far, 0 to 100: a bar under the tile ("Uploading notes.txt"). */
  progress?: number;
  /** The upload failed: this text, in the danger tone, in place of `detail`. */
  error?: string;
  /** With `error`: a Retry button ("Retry uploading notes.txt"). */
  onRetry?: () => void;
}

const pressable = (palette: ReturnType<typeof kitTheme>['palette']) => ({
  margin: 0,
  border: 'none',
  cursor: 'pointer',
  outline: 'none',
  '&:focus-visible': focusRing(palette, 0),
  '&[aria-busy="true"]': { cursor: 'progress' },
});

const ImageButton = styled('button', { shouldForwardProp: transientProps })<{ $on: Surface; $w: number; $h: number; $fill?: boolean }>(
  ({ theme, $on, $w, $h, $fill }) => {
    const { palette } = kitTheme(theme);
    return {
      ...pressable(palette),
      position: 'relative',
      display: 'block',
      padding: 0,
      // The box is fixed before the picture loads (its aspect ratio holds as it shrinks), so the list never shifts.
      width: $fill ? '100%' : `${$w}px`,
      maxWidth: '100%',
      aspectRatio: $fill ? '16 / 9' : `${$w} / ${$h}`,
      // A narrow column shrinks the box with its shape, but never under the smallest side (the picture letterboxes).
      minHeight: `${IMAGE_MIN_SIDE}px`,
      overflow: 'hidden',
      borderRadius: `${tokens.radius.md}px`,
      background: standOutFill(palette, $on),
    };
  },
);

const Picture = styled('img')({
  display: 'block',
  width: '100%',
  height: '100%',
  // Contain: an extreme shape is letterboxed in its (clamped) box, never cropped to a sliver.
  objectFit: 'contain',
});

const Centred = styled('span')(({ theme }) => {
  const { palette } = kitTheme(theme);
  return {
    position: 'absolute',
    inset: 0,
    display: 'flex',
    alignItems: 'center',
    justifyContent: 'center',
    gap: `${tokens.space.xs}px`,
    padding: `${tokens.space.sm}px`,
    color: palette.textSecondary,
    fontFamily: theme.typography.fontFamily,
    fontSize: `${tokens.text.small.size}px`,
    lineHeight: `${tokens.text.small.line}px`,
    overflowWrap: 'anywhere',
    textAlign: 'center',
  };
});

/** Play, in a round badge over a video's still. */
const PlayBadge = styled('span')(({ theme }) => {
  const { palette } = kitTheme(theme);
  return {
    position: 'absolute',
    top: '50%',
    left: '50%',
    transform: 'translate(-50%, -50%)',
    display: 'flex',
    alignItems: 'center',
    justifyContent: 'center',
    width: `${tokens.control.lg}px`,
    height: `${tokens.control.lg}px`,
    borderRadius: `${tokens.radius.full}px`,
    background: palette.accent,
    color: palette.onAccent,
  };
});

/** A video playing in its box: the browser's own controls. */
const VideoBox = styled('div', { shouldForwardProp: transientProps })<{ $on: Surface; $w: number; $h: number; $fill: boolean }>(
  ({ theme, $on, $w, $h, $fill }) => ({
    position: 'relative',
    width: $fill ? '100%' : `${$w}px`,
    maxWidth: '100%',
    aspectRatio: $fill ? '16 / 9' : `${$w} / ${$h}`,
    minHeight: `${IMAGE_MIN_SIDE}px`,
    overflow: 'hidden',
    borderRadius: `${tokens.radius.md}px`,
    background: standOutFill(kitTheme(theme).palette, $on),
    '& video': { display: 'block', width: '100%', height: '100%', objectFit: 'contain' },
  }),
);

/**
 * A box under either of these has no room for the loading view's words. With the browser's controls in the box (a
 * later wait) they take their height from it too.
 */
const WORDS_MIN = { width: tokens.space['3xl'] * 5, height: tokens.control.lg * 2 };

/**
 * The browser's player in its box, under the loading view until it has a picture, and again while it buffers. Its
 * controls appear with the first frame, when playback is held back, or on an error.
 */
function VideoPlayer({ box, on, fill, name, src, poster, tabIndex, player }: {
  box: { width: number; height: number };
  on: Surface;
  fill: boolean;
  name: string;
  src: string;
  poster?: string;
  tabIndex: number;
  player: (element: HTMLVideoElement | null) => void;
}): JSX.Element {
  const wait = useVideoWait();
  const { ref: waitRef } = wait;
  const attach = useCallback(
    (element: HTMLVideoElement | null) => {
      waitRef(element);
      player(element);
    },
    [waitRef, player],
  );
  // A `fill` box is a card's width: room for the words.
  const compact = !fill && (box.width < WORDS_MIN.width || box.height < WORDS_MIN.height + (wait.controls ? CONTROLS_HEIGHT : 0));
  return (
    <VideoBox $on={on} $w={box.width} $h={box.height} $fill={fill}>
      {/* eslint-disable-next-line jsx-a11y/media-has-caption -- a file someone sent has no caption track to give */}
      <video ref={attach} src={src} poster={poster} controls={wait.controls} playsInline preload="metadata" aria-label={name} tabIndex={tabIndex} {...wait.handlers} />
      {wait.waiting && <MediaLoading words="Loading" compact={compact} clearOfControls={wait.controls} />}
      <MediaStatus words={wait.waiting ? 'Loading' : undefined} />
    </VideoBox>
  );
}

/** An audio file playing: its name and size over the browser's own controls. */
const AudioBox = styled('div', { shouldForwardProp: transientProps })<{ $on: Surface }>(({ theme, $on }) => ({
  display: 'flex',
  flexDirection: 'column',
  gap: `${tokens.space.sm}px`,
  width: '100%',
  maxWidth: `${IMAGE_MAX.width}px`,
  boxSizing: 'border-box',
  padding: `${tokens.space.sm}px ${tokens.space.md}px`,
  borderRadius: `${tokens.radius.md}px`,
  background: standOutFill(kitTheme(theme).palette, $on),
  color: kitTheme(theme).palette.text,
  fontFamily: theme.typography.fontFamily,
  '& audio': { display: 'block', width: '100%', height: `${tokens.control.md}px` },
}));

const AudioHead = styled('div')({ display: 'flex', alignItems: 'center', gap: `${tokens.space.md}px`, minWidth: 0 });

const FileButton = styled('button', { shouldForwardProp: transientProps })<{ $on: Surface; $note?: boolean }>(({ theme, $on, $note = false }) => {
  const { palette } = kitTheme(theme);
  return {
    ...pressable(palette),
    display: 'flex',
    alignItems: 'center',
    gap: `${tokens.space.md}px`,
    width: '100%',
    // A long name is cut rather than widening the row past what stands beside it (Remove)
    minWidth: 0,
    maxWidth: `${IMAGE_MAX.width}px`,
    boxSizing: 'border-box',
    padding: `${tokens.space.sm}px ${tokens.space.md}px`,
    borderRadius: `${tokens.radius.md}px`,
    background: standOutFill(palette, $on),
    color: palette.text,
    textAlign: 'start',
    fontFamily: theme.typography.fontFamily,
    '@media (hover: hover)': { '&:hover': { background: mix(palette.text, tintBase(palette, $on), tokens.state.hover) } },
    // A note may take two lines: it takes the room of the row's padding for the second, so the row is as tall as
    // without a note
    ...($note && {
      height: `${tokens.space.sm * 2 + tokens.text.body.line + tokens.text.small.line}px`,
      paddingBlock: 0,
    }),
  };
});

/** A queued picture's thumbnail in a file row, in the paperclip's place. */
const Thumb = styled('img')({
  flex: `0 0 ${tokens.avatar.md}px`,
  width: `${tokens.avatar.md}px`,
  height: `${tokens.avatar.md}px`,
  objectFit: 'cover',
  borderRadius: `${tokens.radius.sm}px`,
});

/** The tile and its Remove button, with the progress bar or the failure under them. */
const Wrap = styled('div')({
  display: 'flex',
  flexDirection: 'column',
  gap: `${tokens.space.xs}px`,
  minWidth: 0,
  maxWidth: `${IMAGE_MAX.width}px`,
  width: '100%',
});

const Line = styled('div')({ display: 'flex', alignItems: 'center', gap: `${tokens.space.xs}px`, minWidth: 0 });

const Failure = styled('div')(({ theme }) => ({
  display: 'flex',
  flexWrap: 'wrap',
  alignItems: 'center',
  gap: `${tokens.space.sm}px`,
  color: kitTheme(theme).palette.danger,
  fontFamily: theme.typography.fontFamily,
  fontSize: `${tokens.text.small.size}px`,
  lineHeight: `${tokens.text.small.line}px`,
  overflowWrap: 'anywhere',
}));

const FileText = styled('span')({ flex: '1 1 auto', minWidth: 0, display: 'flex', flexDirection: 'column' });

const FileName = styled('span')({
  minWidth: 0,
  overflow: 'hidden',
  textOverflow: 'ellipsis',
  whiteSpace: 'nowrap',
  fontSize: `${tokens.text.body.size}px`,
  lineHeight: `${tokens.text.body.line}px`,
});

const FileDetail = styled('span')(({ theme }) => ({
  fontSize: `${tokens.text.small.size}px`,
  lineHeight: `${tokens.text.small.line}px`,
  color: kitTheme(theme).palette.textSecondary,
}));

/** A box's note: centred lines, cut where the box is too small for them (the button's name says all of it). */
const BoxNote = styled(Centred)({ flexDirection: 'column', overflow: 'hidden' });

const Action = styled('span')(({ theme }) => ({
  flex: 'none',
  color: kitTheme(theme).palette.accentText,
  fontSize: `${tokens.text.small.size}px`,
  lineHeight: `${tokens.text.small.line}px`,
}));

/** A row's first line with its action at the end. */
const NameLine = styled('span')({ display: 'flex', alignItems: 'center', gap: `${tokens.space.sm}px`, minWidth: 0 });

const NoteLine = styled(FileDetail)({
  display: '-webkit-box',
  WebkitBoxOrient: 'vertical',
  WebkitLineClamp: 2,
  overflow: 'hidden',
});

/**
 * A file sent with a message (`MessageRow`'s `attachments`), or one on its way: queued in the composer's tray
 * (`onRemove`, no `onOpen`) or uploading under a pending message (`progress`, `error` with `onRetry`). An image is drawn in a box sized from its known
 * width and height before the picture arrives, so a late picture never moves the list; pressing it opens the image.
 * A video gets the same box with its still and Play, and plays in it once the screen gives its address; an audio
 * file is a row with Play, and plays in place the same way. Nothing plays before it is pressed. Any other file is a
 * row with its name and size; pressing it downloads the file.
 */
export function AttachmentTile({ onRemove, progress, error, onRetry, ...tile }: AttachmentTileProps): JSX.Element {
  if (onRemove === undefined && progress === undefined && error === undefined) return <Tile {...tile} />;
  const name = stripBidi(tile.name);
  return (
    <Wrap>
      <Line>
        <Tile {...tile} detail={error === undefined ? tile.detail : undefined} />
        {onRemove !== undefined && (
          <IconButton icon="X" size="sm" variant="ghost" label={`Remove ${name}`} onClick={onRemove} />
        )}
      </Line>
      {error !== undefined ? (
        <Failure>
          <span>{error}</span>
          {onRetry !== undefined && (
            <Button variant="text" size="sm" aria-label={`Retry uploading ${name}`} onClick={onRetry}>
              Retry
            </Button>
          )}
        </Failure>
      ) : progress !== undefined ? (
        <LinearProgress label={`Uploading ${name}`} value={progress} />
      ) : null}
    </Wrap>
  );
}

function Tile({
  kind,
  name: shownName,
  detail,
  src,
  poster,
  remote = false,
  onLoadError,
  onPlayError,
  width,
  height,
  fill = false,
  onOpen,
  busy = false,
  note,
  action,
}: Omit<AttachmentTileProps, 'onRemove' | 'progress' | 'error' | 'onRetry'>): JSX.Element {
  const name = stripBidi(shownName);
  const on = useSurface();
  const tabIndex = useRowTabIndex();
  const [failed, setFailed] = useState(false);
  // Play was pressed with focus on it: when the player replaces the button, focus moves to the player (never the page).
  const focusPlayer = useRef(false);
  const player = useRef<HTMLMediaElement | null>(null);
  const keepPlayer = useCallback((element: HTMLVideoElement | null) => {
    player.current = element;
  }, []);
  const playing = (kind === 'video' || kind === 'audio') && src !== undefined;
  // Where the audio was when it was last reloaded; null once it has played on from there.
  const reloadedAt = useRef<number | null>(null);
  const reload = async (audio: HTMLAudioElement) => {
    const at = audio.currentTime;
    const wasPlaying = !audio.paused;
    if (onPlayError === undefined || reloadedAt.current !== null) return onLoadError?.();
    reloadedAt.current = at;
    if (!(await onPlayError())) return onLoadError?.();
    audio.autoplay = wasPlaying;
    audio.addEventListener('loadedmetadata', () => void (audio.currentTime = at), { once: true });
    audio.load();
  };
  useLayoutEffect(() => {
    if (playing && focusPlayer.current) {
      focusPlayer.current = false;
      player.current?.focus({ preventScroll: true });
    }
  }, [playing]);
  const press = (event?: { currentTarget: Element }) => {
    if (kind === 'video' || kind === 'audio') {
      focusPlayer.current = event !== undefined && event.currentTarget.contains(document.activeElement);
    }
    if (!busy) onOpen?.();
  };
  const pressable = onOpen !== undefined;
  if (note !== undefined) {
    const label = [name, note === name ? undefined : note, action].filter(Boolean).join(', ');
    // The same elements as the tile without a note, so focus stays on it
    const role = pressable
      ? { type: 'button' as const, tabIndex, 'aria-busy': busy || undefined, 'aria-disabled': busy || undefined, onClick: press }
      : { as: 'div' as const, role: 'group' };
    if (kind === 'image' || kind === 'video') {
      const box = imageBox(width, height);
      const compact = box.width < WORDS_MIN.width || box.height < WORDS_MIN.height;
      return (
        <ImageButton {...role} aria-label={label} $on={on} $w={box.width} $h={box.height} $fill={fill && kind === 'video'}>
          <BoxNote aria-hidden="true">
            {compact ? (
              <Icon name={kind === 'image' ? 'Image' : 'Play'} size="sm" />
            ) : (
              <>
                <span dir="auto">{note}</span>
                {action !== undefined && <Action>{action}</Action>}
              </>
            )}
          </BoxNote>
        </ImageButton>
      );
    }
    return (
      <FileButton {...role} aria-label={label} $on={on} $note>
        <Icon name={kind === 'audio' ? 'Music' : 'Paperclip'} size="md" tone="secondary" />
        <FileText aria-hidden="true">
          <NameLine>
            <FileName dir="auto">{name}</FileName>
            {action !== undefined && <Action>{action}</Action>}
          </NameLine>
          <NoteLine>{note}</NoteLine>
        </FileText>
      </FileButton>
    );
  }
  if (!pressable) {
    // A queued file: a row with its thumbnail (a picture) or the paperclip, its name and size; nothing to press.
    return (
      <FileButton as="div" role="group" aria-label={`${name}${detail ? `, ${detail}` : ''}`} $on={on}>
        {src !== undefined ? <Thumb src={src} alt="" /> : <Icon name="Paperclip" size="md" tone="secondary" />}
        <FileText aria-hidden="true">
          <FileName dir="auto">{name}</FileName>
          {detail !== undefined && <FileDetail>{detail}</FileDetail>}
        </FileText>
      </FileButton>
    );
  }
  const sized = detail ? `${name}, ${detail}` : name;
  if (kind === 'video') {
    const box = imageBox(width, height);
    if (src !== undefined) {
      return (
        <VideoPlayer
          key={src}
          box={box}
          on={on}
          fill={fill}
          name={name}
          src={src}
          poster={poster}
          tabIndex={tabIndex ?? 0}
          player={keepPlayer}
        />
      );
    }
    return (
      <ImageButton
        type="button"
        tabIndex={tabIndex}
        aria-label={`Play video ${sized}`}
        aria-busy={busy || undefined}
        onClick={press}
        $on={on}
        $w={box.width}
        $h={box.height}
        $fill={fill}
      >
        {poster !== undefined && !failed && (
          <Picture src={poster} alt="" loading="lazy" decoding="async" onError={() => setFailed(true)} />
        )}
        {busy ? (
          // The button says it is busy.
          <MediaLoading words="Loading" compact={!fill && (box.width < WORDS_MIN.width || box.height < WORDS_MIN.height)} />
        ) : (
          <PlayBadge aria-hidden="true">
            <Icon name="Play" size="lg" />
          </PlayBadge>
        )}
      </ImageButton>
    );
  }
  if (kind === 'audio' && src !== undefined) {
    return (
      <AudioBox $on={on} role="group" aria-label={sized}>
        <AudioHead aria-hidden="true">
          <Icon name="Music" size="md" tone="secondary" />
          <FileText>
            <FileName dir="auto">{name}</FileName>
            {detail !== undefined && <FileDetail>{detail}</FileDetail>}
          </FileText>
        </AudioHead>
        {/* eslint-disable-next-line jsx-a11y/media-has-caption -- a file someone sent has no caption track to give */}
        <audio
          ref={(el) => void (player.current = el)}
          src={src}
          controls
          autoPlay
          preload="metadata"
          aria-label={name}
          tabIndex={tabIndex ?? 0}
          onError={(event) => void reload(event.currentTarget)}
          onTimeUpdate={(event) => {
            if (reloadedAt.current !== null && event.currentTarget.currentTime > reloadedAt.current + 1) reloadedAt.current = null;
          }}
        />
      </AudioBox>
    );
  }
  if (kind === 'image') {
    const box = imageBox(width, height);
    return (
      <ImageButton
        type="button"
        tabIndex={tabIndex}
        aria-label={`Open image ${name}`}
        aria-busy={busy || undefined}
        onClick={press}
        $on={on}
        $w={box.width}
        $h={box.height}
      >
        {src !== undefined && !failed ? (
          <Picture
            src={src}
            alt=""
            loading="lazy"
            decoding="async"
            referrerPolicy={remote ? 'no-referrer' : undefined}
            onError={() => {
              setFailed(true);
              onLoadError?.();
            }}
          />
        ) : failed ? (
          <Centred>
            <Icon name="Image" size="sm" />
            <span dir="auto">{name}</span>
          </Centred>
        ) : null}
        {busy && (
          <Centred>
            <Spinner size="md" />
          </Centred>
        )}
      </ImageButton>
    );
  }
  const audio = kind === 'audio';
  return (
    <FileButton
      type="button"
      tabIndex={tabIndex}
      aria-label={`${audio ? 'Play audio' : 'Download'} ${sized}`}
      aria-busy={busy || undefined}
      onClick={press}
      $on={on}
    >
      {audio ? (
        <Icon name="Music" size="md" tone="secondary" />
      ) : src !== undefined ? (
        <Thumb src={src} alt="" />
      ) : (
        <Icon name="Paperclip" size="md" tone="secondary" />
      )}
      <FileText aria-hidden="true">
        <FileName dir="auto">{name}</FileName>
        {detail !== undefined && <FileDetail>{detail}</FileDetail>}
      </FileText>
      {busy ? <Spinner size="sm" /> : audio ? <Icon name="Play" size="md" tone="secondary" /> : null}
    </FileButton>
  );
}
