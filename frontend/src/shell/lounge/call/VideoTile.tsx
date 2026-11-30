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
  /** Instead of the tile's own words ("Your screen"). */
  label?: string;
} & MediaTileControl;

export function VideoTile({ tile, mirrored, status, label, ...control }: VideoTileProps): JSX.Element {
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
      {...control}
    />
  );
}
