import { useCallback, useRef, type JSX, type MouseEvent, type ReactNode } from 'react';
import { keyframes, styled, type CSSObject } from '@mui/material/styles';
import { tokens } from '../../theme/generated/tokens';
import { kitTheme } from '../theme/KitProvider';
import { SurfaceContext, standOutFill, tintBase, useSurface, type Surface } from '../theme/onSurface';
import { transientProps } from '../theme/transientProps';
import { Avatar, type AvatarSize } from './Avatar';
import { Icon, type IconProps } from './Icon';
import { IconButton } from '../controls/IconButton';
import { InfoMark } from '../controls/InfoMark';
import { enterFullScreen } from './fullScreen';
import { focusRing } from '../theme/states';
import { UNNAMED } from './unnamed';
import { NOTE_PULSE_MIN } from './absentNote';
import { SPEAKING_ATTRIBUTE, speakingRing } from './speaking';

/** What the tile can mark about its person: `deafened` (hears nobody) and `muted` (muted by the server). */
export type MediaTileStatus = 'deafened' | 'muted';

const STATUS: Record<MediaTileStatus, { icon: IconProps['name']; label: string }> = {
  deafened: { icon: 'HeadphoneOff', label: 'Deafened' },
  muted: { icon: 'MicOff', label: 'Server muted' },
};

/**
 * One control per clickable surface: either the whole tile is the button (`onPress`, named by `pressLabel`), or
 * one `action` button sits over a `screen` or `camera` tile (an `avatar` tile draws no action). Never both: a button
 * cannot hold a button.
 *
 * `cornerAction` (top right, before the status marks) and `footAction` (bottom right) are one small IconButton each,
 * over a `screen` or `camera` tile's picture. With a pointer that hovers they show on hover, on focus within the
 * tile and while the button's popover is open (and always when marked `data-kit-keep`); on touch they stay.
 */
export type MediaTileControl =
  | { action?: ReactNode; cornerAction?: ReactNode; footAction?: ReactNode; onPress?: never; pressLabel?: never }
  | { action?: never; cornerAction?: never; footAction?: never; onPress: () => void; pressLabel: string };

interface MediaTileBaseProps {
  /** Whose tile or what it shows: the accessible name, the caption, and where an avatar tile's initials come from. */
  label: string;
  /** `screen` shows a shared screen whole; `camera` fills the box; `avatar` is the picture of someone with no video. */
  kind: 'screen' | 'camera' | 'avatar';
  /** Someone is talking: the speaking ring, and ", speaking" in the name. */
  speaking?: boolean;
  /** The soundboard sound the person is playing: its emoji (a speaker without one) and name, top left. */
  sound?: { emoji: string | null; name: string };
  /**
   * A callback ref for the tile's `<video>` element (a `screen` or `camera` tile): called with the element when it
   * is drawn and with `null` when it goes. The element is drawn only while this is set, and never for `avatar`, and
   * it is replaced whenever `kind` crosses `avatar`, this is set or unset, or the tile remounts: attach the stream
   * in the callback, detach on `null`. (A ref object would not be told about the new element.)
   */
  videoRef?: (element: HTMLVideoElement | null) => void;
  /**
   * A button in the top corner that shows the video full screen, in the browser's own player on an iPhone (where
   * only a video element can go full screen). Only on a tile with video that is not itself a button.
   */
  fullScreen?: boolean;
  /** The person's picture, shown on an `avatar` tile (no video) in place of the initials. */
  avatarSrc?: string;
  /** Small marks in the top corner (deafened, server muted), each with an accessible label. */
  status?: readonly MediaTileStatus[];
  /**
   * Their app keeps the call's voices for a replay: a mark beside the status marks that says this sentence. On a
   * tile that is not a button it can be pressed to read it; a pressable tile says it in its name.
   */
  replayNote?: string;
  /** Mirror the video left to right: your own camera, as in a mirror. Picture only; the stream is untouched. */
  mirrored?: boolean;
  /**
   * A few words about the picture in the top-left corner (a shared screen's "1080p 60"). Drawn over the picture, so
   * it comes and goes without moving anything. Not for a tile with a `sound`, which has that corner.
   */
  detail?: string;
  /**
   * The context menu on the tile (a right-click, or the menu key): called with the viewport point, and the browser's
   * own menu is kept back so the screen can open the kit's actions menu there. From the keyboard it is the tile's
   * bottom-left corner. The tile is not made a second button; give the screen a visible actions button too.
   */
  onOpenActions?: (at: { x: number; y: number }) => void;
  /**
   * An `avatar` tile for someone who is not here: the picture and name greyed back, and `note` ("Calling…",
   * "Not in the call") in full strength under the name. Said in the tile's name too (`Aiko, Calling…`).
   */
  absent?: { note: string; pulse?: boolean };
}

export type MediaTileProps = MediaTileBaseProps & MediaTileControl;

/** The shape of video: width to height. */
const RATIO = '16 / 9';

/** What the centred avatar, gap and label take (`space.md` padding each side, `space.sm` between, one meta line). */
const stackHeight = (avatar: AvatarSize, padding: number) =>
  2 * padding + tokens.avatar[avatar] + tokens.space.sm + tokens.text.meta.line;
/** The tile width at which a 16:9 box is as high as that stack. */
const widthFor = (height: number) => Math.ceil((height * 16) / 9);
/** Tile widths (container query breakpoints): below the first the avatar steps down, then the padding, then the label goes. */
const FITS_XL = widthFor(stackHeight('xl', tokens.space.md));
const FITS_LG = widthFor(stackHeight('lg', tokens.space.md));
const FITS_MD = widthFor(stackHeight('md', tokens.space.sm));

/**
 * An absent tile has a third line (the note). It keeps its avatar (lg) only while the tile has the height for all
 * three; shorter, the avatar goes and the name and the note are what is left (they are what says who and why).
 */
const NOTE_LINE = tokens.space.sm + tokens.text.meta.line;
const ABSENT_LG = widthFor(stackHeight('lg', tokens.space.md) + NOTE_LINE);

interface RootProps {
  $on: Surface;
  $speaking: boolean;
  $press: boolean;
}

const rootStyle =
  () =>
  ({ theme, $on, $speaking, $press }: RootProps & { theme: Parameters<typeof kitTheme>[0] }): CSSObject => {
    const { palette } = kitTheme(theme);
    return {
      position: 'relative',
      boxSizing: 'border-box',
      width: '100%',
      aspectRatio: RATIO,
      // The avatar tile fits its contents to the tile's own width (see FITS_*).
      containerType: 'inline-size',
      borderRadius: `${tokens.radius.card}px`,
      ...($press && {
        // The whole tile is a button: drop the browser's button look (and sit like the block it replaces).
        display: 'block',
        margin: 0,
        padding: 0,
        border: 0,
        background: 'none',
        font: 'inherit',
        color: 'inherit',
        textAlign: 'inherit',
        cursor: 'pointer',
      }),
      ...($speaking && { boxShadow: speakingRing(palette, tintBase(palette, $on)) }),
      // A screen may move the focus to the tile itself (`tabIndex={-1}`).
      '&:focus-visible': focusRing(palette),
      '@media (hover: hover)': {
        '& [data-kit-reveal]:not(:has([data-kit-keep]))': { opacity: 0 },
        '&:hover [data-kit-reveal], &:focus-within [data-kit-reveal], & [data-kit-reveal]:has([aria-expanded="true"])': {
          opacity: 1,
        },
      },
    };
  };

const Root = styled('div', { shouldForwardProp: transientProps })<RootProps>(rootStyle());
/** The same box as a `<button>`, when the whole tile is pressed. */
const PressRoot = styled('button', { shouldForwardProp: transientProps })<RootProps>(rootStyle());

/** Clips the picture to the rounded corners; the ring on the root is not clipped. */
const Frame = styled('div', { shouldForwardProp: transientProps })<{ $on: Surface }>(({ theme, $on }) => {
  const { palette } = kitTheme(theme);
  return {
    position: 'absolute',
    inset: 0,
    overflow: 'hidden',
    borderRadius: 'inherit',
    background: standOutFill(palette, $on),
    color: palette.text,
    fontFamily: theme.typography.fontFamily,
  };
});

const Video = styled('video', { shouldForwardProp: transientProps })<{ $contain: boolean; $mirrored: boolean }>(({ $contain, $mirrored }) => ({
  position: 'absolute',
  inset: 0,
  width: '100%',
  height: '100%',
  // A shared screen is shown whole; a camera fills the box.
  objectFit: $contain ? 'contain' : 'cover',
  ...($mirrored && { transform: 'scaleX(-1)' }),
}));

/** The top-right corner: the corner action, then the status marks. */
const TopEnd = styled('span')({
  position: 'absolute',
  top: `${tokens.space.sm}px`,
  right: `${tokens.space.sm}px`,
  display: 'inline-flex',
  alignItems: 'center',
  gap: `${tokens.space.xs}px`,
});

/** An opaque round backing for a corner button, so it reads on any picture. */
const Reveal = styled('span')(({ theme }) => {
  const { palette } = kitTheme(theme);
  return {
    display: 'inline-flex',
    borderRadius: `${tokens.radius.full}px`,
    background: palette.surface,
  };
});

const FootEnd = styled('span')({
  position: 'absolute',
  right: `${tokens.space.sm}px`,
  bottom: `${tokens.space.sm}px`,
  display: 'inline-flex',
});

/** The room a corner button takes from the chip or caption across from it. */
const BESIDE_ACTION = tokens.control.sm + tokens.space.xs;

/** The status marks: one opaque chip, so it reads on any picture. */
const StatusChip = styled('span')(({ theme }) => {
  const { palette } = kitTheme(theme);
  return {
    display: 'inline-flex',
    alignItems: 'center',
    gap: `${tokens.space.xs}px`,
    padding: `${tokens.space.xs}px`,
    borderRadius: `${tokens.radius.sm}px`,
    background: palette.surface,
    color: palette.text,
  };
});

/** A pressable mark takes the room of the icon it shows, so the chip is no bigger; its hit area is unchanged. */
const MarkSlot = styled('span')({
  display: 'inline-flex',
  margin: `${-(tokens.control.sm - tokens.icon.sm) / 2}px`,
});

/** Holds the action button over the tile, centred; only the button takes clicks. */
const ActionSlot = styled('div')({
  position: 'absolute',
  inset: 0,
  display: 'flex',
  alignItems: 'center',
  justifyContent: 'center',
  padding: `${tokens.space.sm}px`,
  pointerEvents: 'none',
  '& > *': { pointerEvents: 'auto', maxWidth: '100%' },
});

/** What shows without video: the avatar (for `avatar`) and the label, centred. Padding steps down in a small tile. */
const Centre = styled('div', { shouldForwardProp: transientProps })<{ $absent?: boolean }>(({ $absent }) => ({
  position: 'absolute',
  inset: 0,
  display: 'flex',
  flexDirection: 'column',
  alignItems: 'center',
  justifyContent: 'center',
  gap: `${tokens.space.sm}px`,
  padding: `${tokens.space.md}px`,
  minWidth: 0,
  [`@container (max-width: ${($absent ? ABSENT_LG : FITS_LG) - 1}px)`]: { padding: `${tokens.space.sm}px` },
}));

/**
 * One avatar per step, one shown: xl, then lg, then md as the tile narrows. (CSS cannot change an Avatar's size,
 * so each is drawn and the others are `display: none`: hidden ones are also out of the accessibility tree.)
 */
const AvatarStep = styled('span', { shouldForwardProp: transientProps })<{ $step: 'xl' | 'lg' | 'md'; $absent?: boolean; $pulse?: boolean }>(({ $step, $absent, $pulse }) => ({
  ...($absent
    ? {
        opacity: ABSENT_OPACITY,
        filter: 'grayscale(1)',
        ...($pulse && {
          animation: `${breathe} 1.6s ease-in-out infinite`,
          '@media (prefers-reduced-motion: reduce)': { animation: 'none' },
        }),
        display: $step === 'lg' ? 'inline-flex' : 'none',
        [`@container (max-width: ${ABSENT_LG - 1}px)`]: { display: 'none' },
      }
    : {
        display: $step === 'xl' ? 'inline-flex' : 'none',
        [`@container (max-width: ${FITS_XL - 1}px)`]: { display: $step === 'lg' ? 'inline-flex' : 'none' },
        [`@container (max-width: ${FITS_LG - 1}px)`]: { display: $step === 'md' ? 'inline-flex' : 'none' },
      }),
}));

/** Greyed back: someone who is not in the call. The note under the name keeps full strength. */
const ABSENT_OPACITY = 0.7;

/** The greyed avatar of someone being called breathes between its resting dim and full. */
const breathe = keyframes({ '0%, 100%': { opacity: ABSENT_OPACITY }, '50%': { opacity: 1 } });

const pulse = keyframes({ '0%, 100%': { opacity: 1 }, '50%': { opacity: NOTE_PULSE_MIN } });

/** The line under an absent person's name ("Calling…"); it pulses while someone is being called. */
const Note = styled('span', { shouldForwardProp: transientProps })<{ $pulse: boolean }>(({ theme, $pulse }) => {
  const { palette } = kitTheme(theme);
  return {
    fontFamily: theme.typography.fontFamily,
    fontSize: `${tokens.text.meta.size}px`,
    lineHeight: `${tokens.text.meta.line}px`,
    color: palette.textSecondary,
    maxWidth: '100%',
    overflow: 'hidden',
    textOverflow: 'ellipsis',
    whiteSpace: 'nowrap',
    // No room for a third line in a tile this short: the tile's name still says it.
    [`@container (max-width: ${FITS_MD - 1}px)`]: { display: 'none' },
    ...($pulse && {
      animation: `${pulse} 1.6s ease-in-out infinite`,
      '@media (prefers-reduced-motion: reduce)': { animation: 'none' },
    }),
  };
});

const labelStyle = (theme: Parameters<typeof kitTheme>[0]) => ({
  fontFamily: theme.typography.fontFamily,
  fontSize: `${tokens.text.meta.size}px`,
  lineHeight: `${tokens.text.meta.line}px`,
  fontWeight: tokens.text.bodyStrong.weight,
  overflow: 'hidden',
  textOverflow: 'ellipsis',
  whiteSpace: 'nowrap',
  maxWidth: '100%',
});

/** The sound being played: an opaque chip in the top-left corner, clear of the status marks. */
const SoundChip = styled('span')(({ theme }) => {
  const { palette } = kitTheme(theme);
  return {
    ...labelStyle(theme),
    position: 'absolute',
    top: `${tokens.space.sm}px`,
    left: `${tokens.space.sm}px`,
    maxWidth: '60%',
    boxSizing: 'border-box',
    padding: `${tokens.space.xs}px ${tokens.space.sm}px`,
    borderRadius: `${tokens.radius.sm}px`,
    background: palette.surface,
    color: palette.text,
  };
});

/** The picture's detail: the sound chip's corner and look. */
const DetailChip = styled(SoundChip)({ fontVariantNumeric: 'tabular-nums' });

/** Below FITS_MD the label no longer fits beside the avatar: it goes (the group's name still carries it). */
const CentreLabel = styled('span', { shouldForwardProp: transientProps })<{ $absent?: boolean }>(({ theme, $absent }) => ({
  ...labelStyle(theme),
  ...($absent && { opacity: ABSENT_OPACITY }),
  [`@container (max-width: ${FITS_MD - 1}px)`]: { display: 'none' },
}));

/** Over video the label sits on its own opaque chip, so it reads on any picture. */
const Caption = styled('span', { shouldForwardProp: transientProps })<{ $beside: boolean }>(({ theme, $beside }) => {
  const { palette } = kitTheme(theme);
  return {
    ...labelStyle(theme),
    position: 'absolute',
    left: `${tokens.space.sm}px`,
    bottom: `${tokens.space.sm}px`,
    maxWidth: `calc(100% - ${2 * tokens.space.sm + ($beside ? BESIDE_ACTION : 0)}px)`,
    boxSizing: 'border-box',
    padding: `0 ${tokens.space.sm}px`,
    borderRadius: `${tokens.radius.sm}px`,
    background: palette.surface,
    color: palette.text,
  };
});

/**
 * A 16:9 rounded box for one participant's video, shared screen or avatar. The tile is one group named
 * by `label` (and ", speaking"); the video inside is picture only. With no video it shows the label, and
 * for `avatar` a kit Avatar above it.
 */
export function MediaTile({
  label,
  kind,
  speaking = false,
  sound,
  detail,
  videoRef,
  fullScreen = false,
  avatarSrc,
  status = [],
  replayNote,
  mirrored = false,
  onOpenActions,
  absent,
  action,
  cornerAction,
  footAction,
  onPress,
  pressLabel,
}: MediaTileProps): JSX.Element {
  const on = useSurface();
  const hasVideo = kind !== 'avatar' && videoRef !== undefined;
  // With an action the centre belongs to the button, so the label moves to the corner chip, as over video.
  const captioned = hasVideo || (kind !== 'avatar' && action !== undefined);
  // Corner buttons, like the action, belong to a screen or camera tile.
  const hasCorner = kind !== 'avatar' && cornerAction !== undefined;
  const hasFoot = kind !== 'avatar' && footAction !== undefined;
  const name = label.trim() === '' ? UNNAMED : label;
  const pressable = onPress !== undefined;
  const video = useRef<HTMLVideoElement | null>(null);
  const attach = useCallback(
    (element: HTMLVideoElement | null) => {
      video.current = element;
      videoRef?.(element);
    },
    [videoRef],
  );
  const hasFullScreen = fullScreen && hasVideo && !pressable;
  const pressName = pressable && pressLabel?.trim() ? pressLabel : name;
  // A button's children are presentational and its own label wins, so a pressable tile says its marks in its name.
  const marks = [...status.map((key) => STATUS[key].label.toLowerCase()), ...(replayNote ? [replayNote] : [])];
  const accessibleName = pressable && marks.length > 0 ? [pressName, ...marks].join(', ') : pressName;
  const absentOn = absent !== undefined && kind === 'avatar';
  const presentName = absentOn ? `${accessibleName}, ${absent.note.replace(/…$/, '').toLowerCase()}` : accessibleName;
  const fullName = sound ? `${presentName}, playing ${sound.name}` : presentName;
  // A right-click opens the screen's actions at the cursor instead of the browser's own menu.
  const onContextMenu =
    onOpenActions === undefined
      ? undefined
      : (event: MouseEvent<HTMLElement>) => {
          event.preventDefault();
          // The menu key or Shift+F10 has no cursor: button is -1, and the coordinates are 0,0. Open at the tile.
          if (event.button === -1 || (event.clientX === 0 && event.clientY === 0)) {
            const box = event.currentTarget.getBoundingClientRect();
            onOpenActions({ x: box.left, y: box.bottom });
            return;
          }
          onOpenActions({ x: event.clientX, y: event.clientY });
        };
  const common = {
    'aria-label': speaking ? `${fullName}, speaking` : fullName,
    ...(speaking && { [SPEAKING_ATTRIBUTE]: '' }),
    $on: on,
    $speaking: speaking,
    $press: pressable,
  };
  const children = (
    <>
      <Frame $on={on}>
        {/* The frame is the stand-out fill of its layer; what is drawn on it (the avatar) sits one layer over. */}
        <SurfaceContext value={on === 'fill' ? 'surface' : 'fill'}>
          {captioned ? (
            <>
              {hasVideo && (
                <Video ref={attach} autoPlay muted playsInline aria-hidden="true" $contain={kind === 'screen'} $mirrored={mirrored} />
              )}
              <Caption aria-hidden="true" $beside={hasFoot}>
                {label}
              </Caption>
            </>
          ) : (
            <Centre $absent={absentOn}>
              {kind === 'avatar' && (
                <>
                  <AvatarStep $step="xl" $absent={absentOn} $pulse={absentOn && absent.pulse === true}>
                    <Avatar name={name} src={avatarSrc} size="xl" decorative />
                  </AvatarStep>
                  <AvatarStep $step="lg" $absent={absentOn} $pulse={absentOn && absent.pulse === true}>
                    <Avatar name={name} src={avatarSrc} size="lg" decorative />
                  </AvatarStep>
                  <AvatarStep $step="md" $absent={absentOn} $pulse={absentOn && absent.pulse === true}>
                    <Avatar name={name} src={avatarSrc} size="md" decorative />
                  </AvatarStep>
                </>
              )}
              <CentreLabel aria-hidden="true" $absent={absentOn}>
                {label}
              </CentreLabel>
              {absentOn && (
                <Note aria-hidden="true" $pulse={absent.pulse === true}>
                  {absent.note}
                </Note>
              )}
            </Centre>
          )}
        </SurfaceContext>
        {sound && (
          <SoundChip aria-hidden="true" data-testid="media-tile-sound" title={sound.name}>
            {`${sound.emoji?.trim() || '🔊'} ${sound.name}`}
          </SoundChip>
        )}
        {detail && !sound && <DetailChip data-testid="media-tile-detail">{detail}</DetailChip>}
      </Frame>
      {(hasFullScreen || hasCorner || status.length > 0 || replayNote) && (
        <TopEnd>
          {hasFullScreen && (
            <Reveal data-kit-reveal>
              <IconButton
                icon="Maximize"
                label="Full screen"
                size="sm"
                variant="soft"
                onClick={() => video.current && enterFullScreen(video.current)}
              />
            </Reveal>
          )}
          {hasCorner && <Reveal data-kit-reveal>{cornerAction}</Reveal>}
          {(status.length > 0 || replayNote) && (
            <StatusChip>
              {replayNote &&
                (pressable ? (
                  <Icon name="History" size="sm" tip={replayNote} />
                ) : (
                  <MarkSlot>
                    <InfoMark icon="History" label={replayNote} />
                  </MarkSlot>
                ))}
              {status.map((key) => (
                <Icon key={key} name={STATUS[key].icon} size="sm" label={pressable ? undefined : STATUS[key].label} tip={STATUS[key].label} />
              ))}
            </StatusChip>
          )}
        </TopEnd>
      )}
      {hasFoot && (
        <FootEnd>
          <Reveal data-kit-reveal>{footAction}</Reveal>
        </FootEnd>
      )}
      {/* An action belongs to a screen or camera tile, where the label moves aside; an avatar tile has no room for one. */}
      {action !== undefined && kind !== 'avatar' && <ActionSlot>{action}</ActionSlot>}
    </>
  );
  return pressable ? (
    <PressRoot type="button" onClick={onPress} onContextMenu={onContextMenu} {...common}>
      {children}
    </PressRoot>
  ) : (
    <Root role="group" onContextMenu={onContextMenu} {...common}>
      {children}
    </Root>
  );
}
