import { useCallback, useRef, type JSX } from 'react';
import { MediaTile, type MediaTileControl, type MediaTileStatus } from '../../../kit';
import type { CallVideoTile, CallVideoTrack } from '../../../data/callVideo';
import { tileLabel } from '../pieces/call/callSurfaceText';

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
  /** The soundboard sound they are playing. */
  sound?: { emoji: string | null; name: string };
  /** Instead of the tile's own words ("Your screen"). */
  label?: string;
  /** A right-click (or the menu key) on the tile: open its actions at that point. */
  onOpenActions?: (at: { x: number; y: number }) => void;
} & MediaTileControl;

export function VideoTile({ tile, mirrored, status, sound, label, onOpenActions, ...control }: VideoTileProps): JSX.Element {
  const shown = useRef<{ element: HTMLVideoElement; track: CallVideoTrack } | null>(null);
  const { track } = tile;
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
    },
    [track],
  );
  return (
    <MediaTile
      kind={tile.kind}
      label={label ?? tileLabel(tile)}
      speaking={tile.speaking}
      videoRef={track ? attach : undefined}
      mirrored={mirrored}
      status={status}
      sound={sound}
      onOpenActions={onOpenActions}
      {...control}
    />
  );
}
