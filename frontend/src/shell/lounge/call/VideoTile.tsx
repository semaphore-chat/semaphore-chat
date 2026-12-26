import { useCallback, useEffect, useRef, useState, type JSX } from 'react';
import type { Track } from 'livekit-client';
import { MediaTile, type MediaTileControl, type MediaTileStatus } from '../../../kit';
import type { CallVideoTile, CallVideoTrack } from '../../../data/callVideo';
import { tileLabel } from '../pieces/call/callSurfaceText';
import { useStreamQuality } from '../../../hooks/useStreamQuality';
import { setScreenShareFocused } from '../../../utils/screenShareViewQuality';

/**
 * One watched tile: the video once its track has arrived, the label until then. The track is attached once per
 * `<video>` element and detached from that same element when the element goes (the tile unmounts or stops
 * showing video) or the track changes; a re-render with the same track touches nothing.
 */
export type VideoTileProps = {
  tile: Pick<CallVideoTile, 'name' | 'kind' | 'track' | 'speaking'>;
  /** Your own camera: shown as in a mirror (the picture only). */
  mirrored?: boolean;
  status?: readonly MediaTileStatus[];
  /** Their replay includes voices: the mark's sentence. */
  replayNote?: string;
  /** The soundboard sound they are playing. */
  sound?: { emoji: string | null; name: string };
  /** Instead of the tile's own words ("Your screen"). */
  label?: string;
  /** A right-click (or the menu key) on the tile: open its actions at that point. */
  onOpenActions?: (at: { x: number; y: number }) => void;
  /** A remote screen share on stage: ask for its top layer, however small the view is (screenShareViewQuality). */
  topLayer?: boolean;
  /** Someone else's screen: say on the tile what is arriving ("1080p 60"). */
  showQuality?: boolean;
  /** A button that shows the picture full screen. */
  fullScreen?: boolean;
} & MediaTileControl;

export function VideoTile({
  tile,
  mirrored,
  status,
  replayNote,
  sound,
  label,
  onOpenActions,
  topLayer = false,
  showQuality = false,
  fullScreen,
  ...control
}: VideoTileProps): JSX.Element {
  const shown = useRef<{ element: HTMLVideoElement; track: CallVideoTrack } | null>(null);
  const { track } = tile;
  const [video, setVideo] = useState<HTMLVideoElement | null>(null);
  const quality = useStreamQuality(showQuality ? video : null, track);
  const attach = useCallback(
    (element: HTMLVideoElement | null) => {
      if (shown.current !== null) {
        shown.current.track.detach(shown.current.element);
        shown.current = null;
      }
      if (element !== null && track !== null) {
        track.attach(element);
        shown.current = { element, track };
      }
      setVideo(element);
    },
    [track],
  );
  useEffect(() => {
    if (!topLayer || track === null) return;
    // The stage's track is livekit's own RemoteVideoTrack behind the data layer's narrow type.
    const remote = track as unknown as Track;
    setScreenShareFocused(remote, true);
    return () => setScreenShareFocused(remote, false);
  }, [topLayer, track]);
  return (
    <MediaTile
      kind={tile.kind}
      label={label ?? tileLabel(tile)}
      speaking={tile.speaking}
      videoRef={track ? attach : undefined}
      fullScreen={fullScreen}
      mirrored={mirrored}
      status={status}
      replayNote={replayNote}
      sound={sound}
      detail={quality ?? undefined}
      onOpenActions={onOpenActions}
      {...control}
    />
  );
}
