import type { JSX, ReactNode, Ref } from 'react';
import { styled } from '@mui/material/styles';
import { tokens } from '../../theme/generated/tokens';
import { kitTheme } from '../theme/KitProvider';
import { standOutFill, useSurface, type Surface } from '../theme/onSurface';
import { transientProps } from '../theme/transientProps';
import { Spinner } from './Spinner';

export interface VideoPreviewProps {
  /** Names the video for assistive technology. */
  label: string;
  /** The `<video>` element, for the owner that gives it its source and plays it. */
  videoRef?: Ref<HTMLVideoElement>;
  /** The address is not ready yet: a spinner over the box. */
  busy?: boolean;
  /** What the spinner is called. */
  busyLabel?: string;
  /** Drawn over the top of the box (an Alert when the video could not load). */
  children?: ReactNode;
}

const Box = styled('div', { shouldForwardProp: transientProps })<{ $on: Surface }>(({ theme, $on }) => ({
  position: 'relative',
  width: '100%',
  aspectRatio: '16 / 9',
  overflow: 'hidden',
  borderRadius: `${tokens.radius.md}px`,
  background: standOutFill(kitTheme(theme).palette, $on),
}));

const Video = styled('video')({
  display: 'block',
  width: '100%',
  height: '100%',
  objectFit: 'contain',
});

const Over = styled('div')({ position: 'absolute', insetInline: `${tokens.space.sm}px`, top: `${tokens.space.sm}px` });

const Centre = styled('span')({
  position: 'absolute',
  inset: 0,
  display: 'flex',
  alignItems: 'center',
  justifyContent: 'center',
  pointerEvents: 'none',
});

/**
 * A 16:9 box holding a video the owner drives: it has no controls of its own and no source (set both through
 * `videoRef`), so the screen's buttons are the player.
 */
export function VideoPreview({ label, videoRef, busy = false, busyLabel = 'Loading video', children }: VideoPreviewProps): JSX.Element {
  const on = useSurface();
  return (
    <Box $on={on}>
      {/* The owner's video: a replay of a screen share has no caption track to give. */}
      <Video ref={videoRef} playsInline crossOrigin="use-credentials" aria-label={label} />
      {busy && (
        <Centre>
          <Spinner size="md" label={busyLabel} />
        </Centre>
      )}
      {children !== undefined && <Over>{children}</Over>}
    </Box>
  );
}
