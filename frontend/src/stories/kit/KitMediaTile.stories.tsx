import { useCallback, useEffect, useRef, useState, type JSX } from 'react';
import { Button, IconButton, MediaTile, Menu, type MediaTileProps } from '../../kit';
import { tokens } from '../../theme/generated/tokens';
import { KitStage, Row } from '../fixtures/kitStory';
import { useAnchor } from './useAnchor';

/** A moving picture to stand in for a stream: a canvas drawn once and captured as a MediaStream. */
function useFakeStream(hue: number, text: string) {
  return useCallback(
    (video: HTMLVideoElement | null) => {
      if (video === null || video.srcObject !== null) return;
      const canvas = document.createElement('canvas');
      canvas.width = 640;
      canvas.height = 360;
      const context = canvas.getContext('2d');
      if (context === null || typeof canvas.captureStream !== 'function') return;
      const gradient = context.createLinearGradient(0, 0, 640, 360);
      gradient.addColorStop(0, `hsl(${hue} 60% 38%)`);
      gradient.addColorStop(1, `hsl(${(hue + 60) % 360} 70% 22%)`);
      const paint = () => {
        context.fillStyle = gradient;
        context.fillRect(0, 0, 640, 360);
        context.fillStyle = 'rgba(255,255,255,0.85)';
        context.font = '48px sans-serif';
        context.textAlign = 'center';
        context.fillText(text, 320, 200);
      };
      paint();
      video.srcObject = canvas.captureStream(5);
      // Keep drawing so the captured stream has frames.
      const timer = window.setInterval(paint, 200);
      video.addEventListener('emptied', () => window.clearInterval(timer), { once: true });
    },
    [hue, text],
  );
}

type TileProps = MediaTileProps extends infer P ? (P extends unknown ? Omit<P, 'videoRef'> : never) : never;

function Tile(props: TileProps & { video?: boolean; hue?: number }): JSX.Element {
  const { video = false, hue = 260, ...rest } = props;
  const ref = useFakeStream(hue, rest.label);
  return <MediaTile {...(rest as MediaTileProps)} videoRef={video ? ref : undefined} />;
}

const grid = {
  display: 'grid',
  gridTemplateColumns: 'repeat(auto-fit, minmax(240px, 1fr))',
  gap: tokens.space.lg,
  width: '100%',
} as const;

const KindsBody = () => (
  <>
    <Row label="With video: a shared screen, a camera">
      <div style={grid}>
        <Tile kind="screen" label="dropbear's screen" video hue={200} />
        <Tile kind="camera" label="pri" video hue={320} />
      </div>
    </Row>
    <Row label="No video: avatar, camera and screen show the label">
      <div style={grid}>
        <Tile kind="avatar" label="aiko" />
        <Tile kind="camera" label="kwam3" />
        <Tile kind="screen" label="alexk's screen" />
      </div>
    </Row>
  </>
);

/** The three kinds, with and without a video. */
export const Kinds = () => (
  <KitStage mode="dark">
    <KindsBody />
  </KitStage>
);

export const KindsLight = () => (
  <KitStage mode="light">
    <KindsBody />
  </KitStage>
);

export const KindsTinted = () => (
  <KitStage mode="dark" base="#0d9488" intensity="vibrant">
    <KindsBody />
  </KitStage>
);

const SpeakingBody = () => (
  <Row label="Speaking: the ring, on a camera, a screen and an avatar">
    <div style={grid}>
      <Tile kind="camera" label="dropbear" video hue={140} speaking />
      <Tile kind="screen" label="pri's screen" video hue={30} speaking />
      <Tile kind="avatar" label="dropbear" speaking />
    </div>
  </Row>
);

export const Speaking = () => (
  <KitStage mode="dark">
    <SpeakingBody />
  </KitStage>
);

export const SpeakingLight = () => (
  <KitStage mode="light">
    <SpeakingBody />
  </KitStage>
);

/** A long label in a narrow (200 px) tile: the label is cut with an ellipsis, over video and without. */
export const LongLabel = () => (
  <KitStage mode="dark">
    <div style={{ display: 'flex', flexDirection: 'column', gap: tokens.space.lg, width: 200, maxWidth: '100%' }}>
      <Tile kind="camera" label="Squad Up: dropbear with an extremely long display name" video hue={90} />
      <Tile kind="avatar" label="Squad Up: dropbear with an extremely long display name" />
    </div>
  </KitStage>
);

const SizesBody = () => (
  <>
    {[120, 160, 180, 220].map((width) => (
      <Row key={width} label={`${width} px wide: the avatar and padding step down, then the name goes`}>
        <div style={{ width }}>
          <Tile kind="avatar" label="dropbear" />
        </div>
        <div style={{ width }}>
          <Tile kind="camera" label="pri" video hue={200} />
        </div>
      </Row>
    ))}
    <Row label="Full width">
      <div style={{ width: '100%' }}>
        <Tile kind="avatar" label="dropbear" />
      </div>
    </Row>
  </>
);

/** An avatar tile at 120, 160, 180, 220 px and full width: nothing is cut off at any size. */
export const SmallTiles = () => (
  <KitStage mode="dark">
    <SizesBody />
  </KitStage>
);

export const SmallTilesLight = () => (
  <KitStage mode="light">
    <SizesBody />
  </KitStage>
);

/** The tile is bigger than the viewport allows: two avatar tiles side by side on a phone. */
export const PhonePair = () => (
  <KitStage mode="dark">
    <div style={{ display: 'grid', gridTemplateColumns: '1fr 1fr', gap: tokens.space.md, width: '100%' }}>
      <Tile kind="avatar" label="dropbear" speaking />
      <Tile kind="avatar" label="Squad Up: pri" />
      <Tile kind="camera" label="aiko" video hue={30} />
      <Tile kind="avatar" label="kwam3" />
    </div>
  </KitStage>
);


const AVATAR = `data:image/svg+xml,${encodeURIComponent(
  '<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64"><rect width="64" height="64" fill="#e07a5f"/><circle cx="32" cy="26" r="12" fill="#f4f1de"/><rect x="12" y="42" width="40" height="30" rx="16" fill="#f4f1de"/></svg>',
)}`;

const watch = (name: string) => <Button size="sm" variant="primary">{`Watch ${name}'s screen`}</Button>;

const VoiceBody = () => (
  <>
    <Row label="An offered share (Watch action) and a watched share">
      <div style={grid}>
        <Tile kind="screen" label="dropbear's screen" action={watch('dropbear')} />
        <Tile kind="screen" label="pri's screen" video hue={200} />
      </div>
    </Row>
    <Row label="Pressable strip tiles: the whole tile shows that person on stage">
      <div style={grid}>
        <Tile kind="camera" label="aiko" video hue={30} onPress={() => undefined} pressLabel="Show aiko on stage" />
        <Tile kind="avatar" label="kwam3" speaking onPress={() => undefined} pressLabel="Show kwam3 on stage" />
      </div>
    </Row>
    <Row label="Deafened and server muted marks (avatar, and over video)">
      <div style={grid}>
        <Tile kind="avatar" label="dropbear" status={['deafened']} />
        <Tile kind="avatar" label="pri" status={['muted']} />
        <Tile kind="camera" label="aiko" video hue={140} status={['muted', 'deafened']} />
      </div>
    </Row>
    <Row label="An avatar image, and your own camera mirrored">
      <div style={grid}>
        <Tile kind="avatar" label="pri" avatarSrc={AVATAR} />
        <Tile kind="camera" label="F me (mirrored)" video hue={320} mirrored />
      </div>
    </Row>
    <Row label="Narrow, 160 px: action, status and press">
      <div style={{ width: 160 }}>
        <Tile kind="screen" label="dropbear's screen" action={<Button size="sm" variant="primary">Watch</Button>} status={['muted']} />
      </div>
      <div style={{ width: 160 }}>
        <Tile kind="avatar" label="pri" avatarSrc={AVATAR} status={['deafened']} onPress={() => undefined} pressLabel="Show pri on stage" />
      </div>
    </Row>
  </>
);

/** What the Lounge voice room needs: Watch action, pressable tiles, status marks, avatar image, mirrored camera, 160 px. */
export const VoiceRoom = () => (
  <KitStage mode="dark">
    <VoiceBody />
  </KitStage>
);

export const VoiceRoomLight = () => (
  <KitStage mode="light">
    <VoiceBody />
  </KitStage>
);

function OpenActionsHarness() {
  const [anchor, ref] = useAnchor();
  const [point, setPoint] = useState<{ x: number; y: number } | null>(null);
  return (
    <>
      <div ref={ref} style={{ width: 320 }}>
        <MediaTile kind="camera" label="dropbear" status={['muted']} onOpenActions={setPoint} />
      </div>
      <Menu
        open={point !== null}
        anchor={anchor}
        point={point ?? undefined}
        onClose={() => setPoint(null)}
        label="Tile actions"
        items={[
          { id: 'watch', label: 'Watch screen', onSelect: () => undefined },
          { id: 'pin', label: 'Pin to stage', onSelect: () => undefined },
          { id: 'mute', label: 'Mute for me', tone: 'danger', onSelect: () => undefined },
        ]}
      />
    </>
  );
}

/** A right-click on the tile opens the kit's actions menu at the cursor (the browser's own menu stays hidden). */
export const OpenActions = () => (
  <KitStage mode="dark">
    <Row label="Right-click the tile: the actions menu opens at the cursor">
      <OpenActionsHarness />
    </Row>
  </KitStage>
);

const DetailBody = () => (
  <Row label="What is arriving, top left: over the picture, so nothing moves when it comes">
    <div style={grid}>
      <Tile kind="screen" label="dropbear's screen" video hue={200} detail="1080p 60" />
      <Tile kind="screen" label="pri's screen" video hue={30} detail="4K" status={['deafened']} />
      <Tile kind="screen" label="Squad Up: dropbear with an extremely long display name" video hue={90} detail="1440p 30" />
    </div>
  </Row>
);

export const Detail = () => (
  <KitStage mode="dark">
    <DetailBody />
  </KitStage>
);

export const DetailLight = () => (
  <KitStage mode="light">
    <DetailBody />
  </KitStage>
);

const stop = <IconButton icon="EyeOff" label="Stop watching" size="sm" variant="soft" />;
const volume = <IconButton icon="Volume2" label="Stream volume" size="sm" variant="soft" />;
const mutedVolume = (
  <span data-kit-keep style={{ display: 'contents' }}>
    <IconButton icon="VolumeX" label="Stream volume, muted" size="sm" variant="soft" />
  </span>
);

const CornerActionsBody = () => (
  <Row label="A corner and a foot action: on hover and focus with a mouse, always on touch; a muted mark stays">
    <div style={grid}>
      <Tile
        kind="screen"
        label="dropbear's screen"
        video
        hue={200}
        detail="1080p 60"
        status={['deafened', 'muted']}
        cornerAction={stop}
        footAction={volume}
      />
      <Tile
        kind="screen"
        label="Squad Up: dropbear with an extremely long display name"
        video
        hue={30}
        detail="1440p 30"
        cornerAction={stop}
        footAction={mutedVolume}
      />
    </div>
  </Row>
);

export const CornerActions = () => (
  <KitStage mode="dark">
    <CornerActionsBody />
  </KitStage>
);

/** As hover and keyboard focus show them: the first tile's Stop watching focused. */
export const CornerActionsFocused = () => {
  const host = useRef<HTMLDivElement>(null);
  useEffect(() => {
    host.current?.querySelector<HTMLElement>('[aria-label="Stop watching"]')?.focus();
  }, []);
  return (
    <div ref={host}>
      <KitStage mode="light">
        <CornerActionsBody />
      </KitStage>
    </div>
  );
};

/** A watched shared screen with the full-screen button. */
export const FullScreenButton = () => (
  <KitStage mode="dark">
    <div style={grid}>
      <Tile kind="screen" label="dropbear's screen" video hue={200} fullScreen />
    </div>
  </KitStage>
);
