/**
 * The voice room's own call controls, on the stage's controls row: mic, Deafen, the camera, sharing a screen, and
 * Leave. While mounted, the stage tells the frame to leave its call bar out (`useStageCallControls`), so these are
 * the call's controls in that room; unmount or a crash brings the bar back.
 *
 * `RoomControlsView` is the arrangement (a fake model drives it in the stories); `RoomControls` reads the call:
 * the same model the call bar renders (`useCallBarModel`), the camera and share toggles of the voice connection, and
 * what you may publish here. The camera shows only when `canVideo`; sharing only when `canShare` and the browser can
 * share a screen (`getDisplayMedia`).
 */
import type { JSX } from 'react';
import { IconButton, Spinner, Text, useWidthRange } from '../../../../kit';
import { useStageCallControls } from '../../screen';
import { useCallBarModel, type CallBarModel } from '../../../../data/callBar';
import { useTouchFirst } from '../../../../data/touchFirst';
import { useVoiceConnection } from '../../../../hooks/useVoiceConnection';
import { useLocalMediaState } from '../../../../hooks/useLocalMediaState';
import { useVoicePublishPermissions } from '../../../../hooks/useVoicePublishPermissions';
import { logger } from '../../../../utils/logger';
import { MicControl } from '../../pieces/call/MicControl';

export interface RoomToggle {
  on: boolean;
  toggle(): void;
}

export interface RoomControlsViewProps {
  /** Null while the join has not reached a call yet. */
  model: CallBarModel | null;
  /** Absent: you may not use video here. */
  camera?: RoomToggle;
  /** Absent: you may not share, or this browser cannot. */
  share?: RoomToggle;
}

export function RoomControlsView({ model, camera, share }: RoomControlsViewProps): JSX.Element {
  if (model === null || model.phase === 'connecting') {
    return (
      <div data-testid="lounge-room-controls" role="status" style={{ display: 'contents' }}>
        <Spinner size="sm" />
        <Text tone="secondary">Joining…</Text>
      </div>
    );
  }
  const { actions } = model;
  const reconnecting = model.phase === 'reconnecting';
  return (
    <div data-testid="lounge-room-controls" role="group" aria-label="Call controls" style={{ display: 'contents' }}>
      {reconnecting && (
        <div role="status" style={{ display: 'contents' }}>
          <Spinner size="sm" />
          <Text tone="secondary">{`Reconnecting (${model.reconnectAttempt ?? 1})…`}</Text>
        </div>
      )}
      <MicControl model={model} />
      <IconButton
        icon={model.deafened ? 'HeadphoneOff' : 'Headphones'}
        label="Deafen"
        selected={model.deafened}
        onClick={actions.toggleDeafen}
      />
      {camera && (
        <IconButton
          icon={camera.on ? 'Video' : 'VideoOff'}
          label={camera.on ? 'Turn camera off' : 'Turn camera on'}
          selected={camera.on}
          onClick={camera.toggle}
        />
      )}
      {share && (
        <IconButton
          icon="ScreenShare"
          label={share.on ? 'Stop sharing' : 'Share your screen'}
          selected={share.on}
          onClick={share.toggle}
        />
      )}
      <IconButton
        icon="PhoneOff"
        label="Leave call"
        variant="danger"
        // During a reconnect Leave is the call bar's Cancel.
        onClick={reconnecting ? actions.cancel : actions.leave}
      />
    </div>
  );
}

function settle(what: string, action: () => Promise<unknown>): void {
  action().catch((error: unknown) => logger.warn(`[Voice] Room: ${what} failed:`, error));
}

export function RoomControls(): JSX.Element {
  useStageCallControls();
  const range = useWidthRange();
  const touch = useTouchFirst(range);
  const model = useCallBarModel(touch);
  const { actions } = useVoiceConnection();
  const { isCameraEnabled, isScreenShareEnabled } = useLocalMediaState();
  const { canVideo, canShare } = useVoicePublishPermissions();
  const { toggleVideo, toggleScreenShare } = actions;
  const canGetDisplay = typeof navigator !== 'undefined' && typeof navigator.mediaDevices?.getDisplayMedia === 'function';
  return (
    <RoomControlsView
      model={model}
      camera={canVideo ? { on: isCameraEnabled, toggle: () => settle('camera', toggleVideo) } : undefined}
      share={
        canShare && canGetDisplay
          ? { on: isScreenShareEnabled, toggle: () => settle('share', toggleScreenShare) }
          : undefined
      }
    />
  );
}
