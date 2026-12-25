/** The kit's MediaLoading: the wait for a picture, over white and over a dark picture. */
import { useLayoutEffect, useRef, useState, type ReactNode } from 'react';
import { AttachmentTile, MediaLoading, Stack } from '../../kit';
import { tokens } from '../../theme/generated/tokens';
import { KitStage } from '../fixtures/kitStory';

const svg = (fill: string) =>
  `data:image/svg+xml;utf8,${encodeURIComponent(`<svg xmlns="http://www.w3.org/2000/svg" width="16" height="9"><rect width="16" height="9" fill="${fill}"/></svg>`)}`;

function Over({ fill, width, children }: { fill: string; width?: number; children: ReactNode }) {
  return (
    <div style={{ position: 'relative', width: '100%', maxWidth: width ?? tokens.layout.dialogSm, aspectRatio: '16 / 9', borderRadius: tokens.radius.md, overflow: 'hidden' }}>
      <img src={svg(fill)} alt="" style={{ width: '100%', height: '100%', objectFit: 'cover' }} />
      {children}
    </div>
  );
}

const Pictures = () => (
  <Stack gap="sm" align="start">
    <Over fill="white">
      <MediaLoading words="Loading preview" />
    </Over>
    <Over fill="#1b1b1f">
      <MediaLoading words="Loading" />
    </Over>
    <Over fill="white">
      <MediaLoading words="Still loading, this is taking longer than usual" />
    </Over>
    <Over fill="white" width={tokens.control.lg * 3}>
      <MediaLoading words="Loading" compact />
    </Over>
  </Stack>
);

/** A source that never gives data, so the player stays waiting. */
const never = () => URL.createObjectURL(new MediaSource());
const noop = () => undefined;

/**
 * Keeps the players inside it "told to play, nothing yet", whatever the browser's autoplay rule: the screenshot
 * browser refuses to play without a press, which would show the held-back controls instead of the wait.
 */
function Pending({ children }: { children: ReactNode }) {
  const root = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    root.current?.querySelectorAll('video').forEach((video) => {
      video.play = () => new Promise<void>(() => undefined);
      Object.defineProperty(video, 'paused', { get: () => false, configurable: true });
    });
  }, []);
  return <div ref={root}>{children}</div>;
}

export const OverPictures = () => (
  <KitStage>
    <Pictures />
  </KitStage>
);
export const OverPicturesLight = () => (
  <KitStage mode="light">
    <Pictures />
  </KitStage>
);
/** Video players after Play, nothing to show yet: the view covers the box (the controls appear under it after 10 s). */
export const VideoAttachments = () => {
  const poster = svg('white');
  return (
    <KitStage>
      <Pending>
        <Stack gap="sm" align="start">
          <AttachmentTile kind="video" name="wide.mp4" src={never()} poster={poster} width={1280} height={720} onOpen={noop} />
          <AttachmentTile kind="video" name="tall.mp4" src={never()} poster={poster} width={720} height={1280} onOpen={noop} />
          <AttachmentTile kind="video" name="small.mp4" src={never()} width={160} height={120} onOpen={noop} />
          <AttachmentTile kind="video" name="asking.mp4" poster={poster} width={1280} height={720} onOpen={noop} busy />
        </Stack>
      </Pending>
    </KitStage>
  );
};

/**
 * A video to press Play on, for the browser test of a slow response: it sets `window.slowVideoUrl` to its server.
 * Without one the player waits for ever.
 */
export const PressToPlay = () => {
  const [src, setSrc] = useState<string>();
  return (
    <KitStage>
      <AttachmentTile
        kind="video"
        name="slow.mp4"
        src={src}
        width={1280}
        height={720}
        onOpen={() => setSrc((window as { slowVideoUrl?: string }).slowVideoUrl ?? never())}
      />
    </KitStage>
  );
};
