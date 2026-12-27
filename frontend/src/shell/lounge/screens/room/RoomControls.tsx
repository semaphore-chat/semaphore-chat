/**
 * The voice room's own call controls, on the stage's controls row: mic, Deafen, the camera, sharing a screen,
 * Capture replay (while your share is recorded), the soundboard, voice settings, and Leave. While mounted, the stage tells the frame to leave its call bar out
 * (`useStageCallControls`), so these are the call's controls in that room; unmount or a crash brings the bar back.
 *
 * `RoomControlsView` is the arrangement (a fake model drives it in the stories); `RoomControls` reads the call:
 * the same model the call bar renders (`useCallBarModel`), the camera and share toggles of the voice connection, and
 * what you may publish here. The camera shows only when `canVideo`; sharing only when `canShare` and the browser can
 * share a screen (`getDisplayMedia`). The
 * soundboard shows for any community channel call (`soundboardAvailable`). While the room
 * reconnects, camera and Share are unavailable and say why; a press still goes to the voice layer, whose notice does.
 *
 * On a phone the row is five 48 px controls — mic, Deafen, camera, More, Leave — and More is a Sheet of the actions
 * that do not fit (Share, Capture replay, the soundboard, and voice settings). Voice settings is `RoomVoiceSettings` in a
 * `RoomOverlay`: a Popover beside the cog (after the soundboard), a Sheet on a phone or a touch-first device.
 */
import { useReplayNotice } from '../../../../data/replayNotice';
import { ReplayNotice } from '../../pieces/call/ReplayNotice';
import { useEffect, useRef, useState, type JSX, type Ref, type ReactNode } from 'react';
import { Icon, IconButton, ListRow, Sheet, Spinner, Stack, Text, useWidthRange, type IconName } from '../../../../kit';
import { useStageCallControls } from '../../screen';
import { useCallBarModel, type CallBarModel } from '../../../../data/callBar';
import { soundboardAvailable } from '../../../../data/soundboard';
import { useTouchFirst } from '../../../../data/touchFirst';
import { useReplayBufferActive } from '../../../../contexts/replayBufferActive';
import { useVoiceConnection } from '../../../../hooks/useVoiceConnection';
import { useLocalMediaState } from '../../../../hooks/useLocalMediaState';
import { useVoicePublishPermissions } from '../../../../hooks/useVoicePublishPermissions';
import { logger } from '../../../../utils/logger';
import { screenShareUploadMbps } from '../../../../utils/screenShareQuality';
import { getResolutionConfig } from '../../../../utils/screenShareResolution';
import { DEFAULT_SCREEN_SHARE_SETTINGS } from '../../../../utils/screenShareState';
import { MicControl, MicNotice } from '../../pieces/call/MicControl';
import { RoomOverlay } from './RoomOverlay';
import { RoomSoundboard } from './RoomSoundboard';
import { useEntranceSoundDialog } from '../../pieces/community/useEntranceSoundDialog';
import { useHasOwnEntrance } from '../../../../data/entranceSound';
import { RoomVoiceSettings } from './RoomVoiceSettings';
import { retryableLazy } from '../../pieces/retryableLazy';
import { CaptureUnavailable } from '../../pieces/replay/unavailable';

// The capture dialog (and its trim) is fetched when first opened.
const CaptureDialog = retryableLazy(() => import('../../pieces/replay/CaptureDialog'));

export interface RoomToggle {
  on: boolean;
  toggle(): void;
}

/** The soundboard as the row shows it: the Soundboard button opens the overlay the room renders. */
export interface RoomSoundboardControl {
  open: boolean;
  onOpen(anchor: HTMLElement): void;
}

/** Voice settings as the row shows it: the cog opens the overlay the room renders. */
export interface RoomVoiceSettingsControl {
  open: boolean;
  onOpen(anchor: HTMLElement): void;
}

/** Capture replay as the row shows it: the button opens the dialog the room renders. */
export interface RoomCaptureControl {
  open: boolean;
  onOpen(): void;
}

/** One action that does not fit the phone row, in the More Sheet. */
export interface RoomMoreAction {
  id: string;
  label: string;
  icon: IconName;
  onSelect(): void;
  /** Runs on the press, not after the Sheet has closed: the browser's share picker needs the press. */
  immediate?: boolean;
}

export interface RoomControlsViewProps {
  /** Null while the join has not reached a call yet. */
  model: CallBarModel | null;
  /** Absent: you may not use video here. */
  camera?: RoomToggle;
  /** Absent: you may not share, or this browser cannot. */
  share?: RoomToggle;
  /** Absent: no soundboard in this call. */
  soundboard?: RoomSoundboardControl;
  /** Absent: your screen share is not being recorded for replay. */
  capture?: RoomCaptureControl;
  /** Absent: no voice settings here. */
  voiceSettings?: RoomVoiceSettingsControl;
  /** On a phone: the actions in More, in order (Share, Soundboard, Voice settings). */
  more?: readonly RoomMoreAction[];
  /** Start with More open (stories and tests). */
  moreOpen?: boolean;
  /**
   * A join for this room is running (from a card, or this stage's own press): nothing to press yet, and the row
   * says "Joining…". It covers the gap before the connection reports `isConnecting` (a call elsewhere being left).
   */
  joining?: boolean;
  /** The mic button (`RoomControls` focuses it when the call view replaces the pre-join). */
  micRef?: Ref<HTMLButtonElement>;
}

const UNAVAILABLE_WHILE_RECONNECTING = 'Unavailable while reconnecting';

/** What a share can upload, said where one is started: every web share gets the default settings. */
function uploadLine(): string {
  const { resolution, fps } = DEFAULT_SCREEN_SHARE_SETTINGS;
  const size = getResolutionConfig(resolution, fps);
  const mbps = screenShareUploadMbps(size.width ?? 1920, size.height ?? 1080, fps);
  return `Sharing usually uses about ${mbps} Mbps of your upload.`;
}
export const SCREEN_SHARE_UPLOAD_LINE = uploadLine();

export function RoomControlsView({
  model,
  camera,
  share,
  soundboard,
  capture,
  voiceSettings,
  more,
  moreOpen = false,
  joining = false,
  micRef,
}: RoomControlsViewProps): JSX.Element {
  const phone = useWidthRange() === 'phone';
  const [moreShown, setMoreShown] = useState(moreOpen);
  // A More row opens its feature once the Sheet has closed: two Sheets must not be open at once.
  const [after, setAfter] = useState<(() => void) | null>(null);
  // Off the phone range the Sheet unmounts mid-exit, so its onExited never runs: drop the pending action here
  // instead of letting it fire on the next unrelated close.
  useEffect(() => {
    if (phone) return;
    setMoreShown(false);
    setAfter(null);
  }, [phone]);
  if (joining || model === null || model.phase === 'connecting') {
    return (
      <div data-testid="lounge-room-controls" role="status" style={{ display: 'contents' }}>
        <Spinner size="sm" />
        <Text tone="secondary">Joining…</Text>
      </div>
    );
  }
  const { actions } = model;
  const reconnecting = model.phase === 'reconnecting';
  const unavailableTip = reconnecting ? UNAVAILABLE_WHILE_RECONNECTING : undefined;
  const size = phone ? 'lg' : undefined;
  const chooseMore = (action: RoomMoreAction) => {
    if (action.immediate) action.onSelect();
    else setAfter(() => action.onSelect);
    setMoreShown(false);
  };
  return (
    <div data-testid="lounge-room-controls" role="group" aria-label="Call controls" style={{ display: 'contents' }}>
      {reconnecting && (
        <div role="status" style={{ display: 'contents' }}>
          <Spinner size="sm" />
          <Text tone="secondary">{`Reconnecting (${model.reconnectAttempt ?? 1})…`}</Text>
        </div>
      )}
      {/* Full width, so it takes its own line above the buttons. */}
      <MicNotice model={model} />
      <MicControl model={model} buttonRef={micRef} size={size} />
      <IconButton
        icon={model.deafened ? 'HeadphoneOff' : 'Headphones'}
        label="Deafen"
        tip={model.deafened ? 'Undeafen' : 'Deafen'}
        selected={model.deafened}
        size={size}
        onClick={actions.toggleDeafen}
      />
      {camera && (
        <IconButton
          icon={camera.on ? 'Video' : 'VideoOff'}
          label={camera.on ? 'Turn camera off' : 'Turn camera on'}
          selected={camera.on}
          size={size}
          tip={unavailableTip}
          aria-disabled={reconnecting}
          onClick={camera.toggle}
          onUnavailablePress={camera.toggle}
        />
      )}
      {share && !phone && (
        <IconButton
          icon="ScreenShare"
          label={share.on ? 'Stop sharing' : 'Share your screen'}
          selected={share.on}
          tip={unavailableTip ?? (share.on ? undefined : `Share your screen. ${SCREEN_SHARE_UPLOAD_LINE}`)}
          aria-disabled={reconnecting}
          onClick={share.toggle}
          onUnavailablePress={share.toggle}
        />
      )}
      {capture && !phone && (
        <IconButton icon="ImagePlay" label="Capture replay" aria-expanded={capture.open} onClick={capture.onOpen} />
      )}
      {soundboard && !phone && (
        <IconButton
          icon="Music"
          label="Open soundboard"
          aria-expanded={soundboard.open}
          onClick={(event) => soundboard.onOpen(event.currentTarget)}
        />
      )}
      {voiceSettings && !phone && (
        <IconButton
          icon="Settings"
          label="Voice settings"
          aria-expanded={voiceSettings.open}
          onClick={(event) => voiceSettings.onOpen(event.currentTarget)}
        />
      )}
      {phone && (
        <IconButton
          icon="Ellipsis"
          label="More"
          size="lg"
          aria-expanded={moreShown}
          onClick={() => {
            setAfter(null);
            setMoreShown(true);
          }}
        />
      )}
      <IconButton
        icon="PhoneOff"
        label="Leave call"
        variant="danger"
        size={size}
        // During a reconnect Leave is the call bar's Cancel.
        onClick={reconnecting ? actions.cancel : actions.leave}
      />
      {phone && more !== undefined && (
        <Sheet
          open={moreShown}
          onClose={() => setMoreShown(false)}
          onExited={() => {
            const run = after;
            setAfter(null);
            run?.();
          }}
          title="More"
        >
          <Stack gap="xs">
            {more.map((action) => {
              const off = reconnecting && action.id === 'share';
              const starting = action.id === 'share' && !share?.on;
              return (
                <ListRow
                  key={action.id}
                  size="lg"
                  primary={action.label}
                  wrap
                  secondary={off ? UNAVAILABLE_WHILE_RECONNECTING : starting ? SCREEN_SHARE_UPLOAD_LINE : undefined}
                  disabled={off}
                  leading={<Icon name={action.icon} size="md" tone="secondary" />}
                  onClick={() => chooseMore(action)}
                />
              );
            })}
          </Stack>
        </Sheet>
      )}
    </div>
  );
}

function settle(what: string, action: () => Promise<unknown>): void {
  action().catch((error: unknown) => logger.warn(`[Voice] Room: ${what} failed:`, error));
}

/** The widest the notice reads well over the controls. */
const NOTICE_WIDTH = 480;

function RoomReplayNotice(): JSX.Element | null {
  const { people } = useReplayNotice();
  if (people.length === 0) return null;
  return (
    <RoomNoticeRow>
      <ReplayNotice />
    </RoomNoticeRow>
  );
}

/** A full row over the call controls, centred (stories use it too). */
export function RoomNoticeRow({ children }: { children: ReactNode }): JSX.Element {
  return (
    <div style={{ flexBasis: '100%', minWidth: 0, display: 'flex', justifyContent: 'center' }}>
      <div style={{ width: '100%', minWidth: 0, maxWidth: NOTICE_WIDTH }}>{children}</div>
    </div>
  );
}

/** Mounted while the controls are on screen: the frame leaves its call bar out meanwhile. */
function StageCallControlsMark(): null {
  useStageCallControls();
  return null;
}

export function RoomControls({
  joining = false,
  register = true,
}: {
  joining?: boolean;
  /**
   * Whether these controls stand in for the frame's call bar (default). A DM's inline call passes false while the
   * call is hidden: it stays mounted, but its controls are not seen, so the bar comes back.
   */
  register?: boolean;
}): JSX.Element {
  const range = useWidthRange();
  const touch = useTouchFirst(range);
  const model = useCallBarModel(touch);
  const { actions } = useVoiceConnection();
  const { isCameraEnabled, isScreenShareEnabled } = useLocalMediaState();
  const { canVideo, canShare } = useVoicePublishPermissions();
  const { toggleVideo, toggleScreenShare } = actions;
  const micRef = useRef<HTMLButtonElement>(null);
  // Offered while the replay recorder runs for your share. The dialog stays once opened, so it can close.
  const canCapture = useReplayBufferActive();
  const [captureOpen, setCaptureOpen] = useState(false);
  const [captureMounted, setCaptureMounted] = useState(false);
  const openCapture = () => {
    setCaptureMounted(true);
    setCaptureOpen(true);
  };
  const [soundboardAnchor, setSoundboardAnchor] = useState<HTMLElement | null>(null);
  const [soundboardOpen, setSoundboardOpen] = useState(false);
  const [settingsAnchor, setSettingsAnchor] = useState<HTMLElement | null>(null);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const canGetDisplay =
    typeof navigator !== 'undefined' && typeof navigator.mediaDevices?.getDisplayMedia === 'function';
  // The call view replaces the pre-join when the join lands: the Join button unmounts, focus falls to the
  // document, and the mic (the first control here) takes it.
  const ready = model !== null && model.phase !== 'connecting';
  useEffect(() => {
    if (ready && document.activeElement === document.body) micRef.current?.focus();
  }, [ready]);
  const share: RoomToggle | undefined =
    canShare && canGetDisplay
      ? {
          on: isScreenShareEnabled,
          toggle: () => settle('share', toggleScreenShare),
        }
      : undefined;
  const communityId =
    model !== null && model.place.kind === 'channel' && soundboardAvailable(model) ? model.place.communityId : null;
  const entrance = useEntranceSoundDialog(communityId);
  const hasEntrance = useHasOwnEntrance(communityId);
  const openSoundboard = (anchor: HTMLElement | null) => {
    setSoundboardAnchor(anchor);
    setSoundboardOpen(true);
  };
  const openSettings = (anchor: HTMLElement | null) => {
    setSettingsAnchor(anchor);
    setSettingsOpen(true);
  };
  const more: RoomMoreAction[] = [
    ...(share
      ? [
          {
            id: 'share',
            label: share.on ? 'Stop sharing' : 'Share your screen',
            icon: 'ScreenShare' as const,
            onSelect: share.toggle,
            immediate: true,
          },
        ]
      : []),
    ...(canCapture ? [{ id: 'capture', label: 'Capture replay', icon: 'ImagePlay' as const, onSelect: openCapture }] : []),
    ...(communityId !== null
      ? [
          {
            id: 'soundboard',
            label: 'Soundboard',
            icon: 'Music' as const,
            onSelect: () => openSoundboard(null),
          },
        ]
      : []),
    {
      id: 'voice-settings',
      label: 'Voice settings',
      icon: 'Settings' as const,
      onSelect: () => openSettings(null),
    },
  ];
  return (
    <>
      {register && <StageCallControlsMark />}
      {/* A row of its own above the buttons; empty (and no row) when there is nothing to say. */}
      <RoomReplayNotice />
      <RoomControlsView
        model={model}
        joining={joining}
        micRef={micRef}
        camera={
          canVideo
            ? {
                on: isCameraEnabled,
                toggle: () => settle('camera', toggleVideo),
              }
            : undefined
        }
        share={share}
        soundboard={
          communityId !== null
            ? {
                open: soundboardOpen,
                onOpen: openSoundboard,
              }
            : undefined
        }
        capture={canCapture ? { open: captureOpen, onOpen: openCapture } : undefined}
        voiceSettings={{ open: settingsOpen, onOpen: openSettings }}
        more={more}
      />
      {captureMounted && (
        <CaptureDialog
          resetKey=""
          pending={null}
          failed={(retry) => (
            <CaptureUnavailable open={captureOpen} onClose={() => setCaptureOpen(false)} onRetry={retry} />
          )}
          props={{
            open: captureOpen,
            communityId: model?.place.kind === 'channel' ? (model.place.communityId ?? undefined) : undefined,
            onClose: () => setCaptureOpen(false),
          }}
        />
      )}
      {communityId !== null && (
        <RoomOverlay
          open={soundboardOpen}
          anchor={soundboardAnchor}
          title="Soundboard"
          onClose={() => setSoundboardOpen(false)}
        >
          <RoomSoundboard
            communityId={communityId}
            open={soundboardOpen}
            onEntranceSound={
              hasEntrance
                ? () => {
                    setSoundboardOpen(false);
                    entrance.open();
                  }
                : undefined
            }
          />
        </RoomOverlay>
      )}
      {entrance.element}
      <RoomOverlay
        open={settingsOpen}
        anchor={settingsAnchor}
        title="Voice settings"
        onClose={() => setSettingsOpen(false)}
      >
        <RoomVoiceSettings
          open={settingsOpen}
          connected={model !== null && model.phase === 'connected'}
          camera={canVideo}
        />
      </RoomOverlay>
    </>
  );
}
