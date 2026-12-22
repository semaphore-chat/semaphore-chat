/**
 * The stage's voice settings (`shell/lounge/screens/room/RoomVoiceSettings`): the device pickers, the permission
 * line and Allow microphone while labels are hidden, the microphone meter with its sensitivity mark (none when
 * listen-only), the way to Voice & video, a disconnected previous device, long names, and light. The phone
 * Sheet is the same panel in the room's overlay.
 */
import type { JSX } from 'react';
import { RoomVoiceSettingsView, type RoomVoiceSettingsViewProps } from '../../shell/lounge/screens/room/RoomVoiceSettings';
import { RoomOverlay } from '../../shell/lounge/screens/room/RoomOverlay';
import type { CallDevice } from '../../data/callDevices';
import { KitStage } from '../fixtures/kitStory';
import { ChatColumn } from '../kit/kitChatFixtures';
import type { ModeName } from '../../theme/derive/derivePalette';

const noop = () => undefined;

const device = (kind: 'mic' | 'speaker' | 'camera', index: number): CallDevice => ({
  deviceId: `${kind}-${index}`,
  label:
    kind === 'mic'
      ? `Microphone ${index} (Fake Audio Input ${index})`
      : kind === 'speaker'
        ? `Speakers ${index} (Fake Audio Output ${index})`
        : `Camera ${index} (Fake Video Input ${index})`,
});

const INPUTS = [device('mic', 1), device('mic', 2), device('mic', 3)];
const OUTPUTS = [device('speaker', 1), device('speaker', 2)];
const CAMERAS = [device('camera', 1), device('camera', 2)];

/** What the browser shows while it hides real names: each device by kind and number, as the data hook does. */
const HIDDEN_LABELS = {
  inputs: INPUTS.map((mic, index) => ({ deviceId: mic.deviceId, label: `Microphone ${index + 1}` })),
  outputs: OUTPUTS.map((speaker, index) => ({ deviceId: speaker.deviceId, label: `Speakers ${index + 1}` })),
  cameras: CAMERAS.map((camera, index) => ({ deviceId: camera.deviceId, label: `Camera ${index + 1}` })),
};

const BASE: RoomVoiceSettingsViewProps = {
  inputs: INPUTS,
  outputs: OUTPUTS,
  cameras: CAMERAS,
  selected: { input: 'mic-1', output: 'speaker-1', camera: 'camera-1' },
  outputSupported: true,
  labelled: true,
  connected: true,
  camera: true,
  canSpeak: true,
  micLevel: 46,
  threshold: 24,
  onAllowMicrophone: noop,
  onSelectInput: noop,
  onSelectOutput: noop,
  onSelectCamera: noop,
  onMoreSettings: noop,
  soundboardVolume: 70,
  onSetSoundboardVolume: noop,
};

function Panel({
  mode = 'dark',
  width = 360,
  ...props
}: { mode?: ModeName; width?: number } & Partial<RoomVoiceSettingsViewProps>): JSX.Element {
  return (
    <KitStage mode={mode}>
      <ChatColumn width={width}>
        <RoomVoiceSettingsView {...BASE} {...props} />
      </ChatColumn>
    </KitStage>
  );
}

/** Microphones, speakers and a camera, with the meter above the more-settings row. */
export const Full = () => <Panel />;
export const FullLight = () => <Panel mode="light" />;
/** A browser without `setSinkId` (Safari, Firefox): no Speakers picker. */
export const NoOutputSupport = () => <Panel outputSupported={false} />;
/** Names hidden until the microphone is granted: the line, Allow microphone, and kind-numbered devices. */
export const NoLabels = () => <Panel labelled={false} {...HIDDEN_LABELS} />;
/** You may listen but not speak: no level meter. */
export const ListenOnly = () => <Panel canSpeak={false} />;
/** The call may not use video: no Camera picker. */
export const NoCamera = () => <Panel camera={false} />;
/** A chosen microphone that is unplugged: the field keeps it, disabled, as classic settings do. */
export const DisconnectedDevice = () => (
  <Panel selected={{ input: 'mic-gone', output: 'speaker-gone', camera: null }} />
);
/** Names longer than the field: cut with an ellipsis; the whole name is in the list. */
export const LongNames = () => (
  <Panel
    inputs={[
      { deviceId: 'mic-1', label: 'Headset Microphone (2- Jabra Evolve2 65 MS Stereo)' },
      { deviceId: 'mic-2', label: 'Yet another microphone with a name that goes on and on' },
    ]}
    selected={{ input: 'mic-1', output: 'speaker-1', camera: 'camera-1' }}
  />
);
/** The same with the microphone not granted, light. */
export const NoLabelsLight = () => <Panel mode="light" labelled={false} {...HIDDEN_LABELS} />;

/** On a phone the same panel arrives as the room's Sheet, over the stage. */
export const PhoneSheet = () => (
  <KitStage mode="dark">
    <RoomOverlay open anchor={null} title="Voice settings" onClose={noop}>
      <RoomVoiceSettingsView {...BASE} />
    </RoomOverlay>
  </KitStage>
);
PhoneSheet.meta = { viewports: ['phone'] };
/** The soundboard turned off on this device. */
export const SoundboardOff = () => <Panel soundboardVolume={0} />;
