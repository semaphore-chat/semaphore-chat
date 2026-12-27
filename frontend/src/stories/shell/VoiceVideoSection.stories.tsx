/**
 * Settings > Voice & video (`shell/lounge/screens/settings/VoiceVideoSection`): the device pickers, the permission
 * line with Allow microphone while names are hidden, no speaker picker without setSinkId, both input modes, the
 * push-to-talk recorder while it waits for a key, a running microphone test, the camera preview, a call's live
 * microphone, a phone and light.
 */
import type { JSX } from 'react';
import type { VoiceVideoSectionViewProps } from '../../shell/lounge/screens/settings/VoiceVideoSection';
import { VoiceVideoSectionView } from '../../shell/lounge/screens/settings/VoiceVideoSection';
import type { CallDevice } from '../../data/callDevices';
import { Card } from '../../kit';
import { tokens } from '../../theme/generated/tokens';
import { KitStage } from '../fixtures/kitStory';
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

const BASE: VoiceVideoSectionViewProps = {
  soundboardVolume: 70,
  onSetSoundboardVolume: () => undefined,
  entranceSoundsOn: true,
  onSetEntranceSoundsOn: noop,
  inputs: INPUTS,
  outputs: OUTPUTS,
  cameras: CAMERAS,
  selected: { input: 'mic-1', output: 'speaker-1', camera: 'camera-1' },
  outputSupported: true,
  labelled: true,
  onAllowMicrophone: noop,
  onSelectInput: noop,
  onSelectOutput: noop,
  onSelectCamera: noop,
  inCall: false,
  micTesting: false,
  micLevel: 0,
  micTestFailed: false,
  onToggleMicTest: noop,
  inputMode: 'voice_activity',
  pushToTalkKeyDisplay: '`',
  voiceActivityThreshold: 24,
  capturingKey: false,
  onToggleKeyCapture: noop,
  onSetInputMode: noop,
  onSetVoiceActivityThreshold: noop,
  echoCancellation: true,
  noiseSuppression: true,
  autoGainControl: true,
  voiceIsolation: false,
  onSetEchoCancellation: noop,
  onSetNoiseSuppression: noop,
  onSetAutoGainControl: noop,
  onSetVoiceIsolation: noop,
  micQuality: 'high',
  onSetMicQuality: noop,
  previewCamera: false,
  onToggleCameraPreview: noop,
  cameraStream: null,
  cameraFailed: false,
};

function Section({
  mode = 'dark',
  ...props
}: { mode?: ModeName } & Partial<VoiceVideoSectionViewProps>): JSX.Element {
  return (
    <KitStage mode={mode}>
      <div style={{ maxWidth: tokens.layout.dialogMd }}>
        <Card padding="lg">
          <VoiceVideoSectionView {...BASE} {...props} />
        </Card>
      </div>
    </KitStage>
  );
}

/** Every group, with a microphone, speakers and a camera. */
export const Full = () => <Section />;

/** The same, light. */
export const FullLight = () => <Section mode="light" />;

/** Names hidden until the microphone is granted: the line, Allow microphone, and kind-numbered devices. */
export const NoLabels = () => <Section labelled={false} {...HIDDEN_LABELS} />;

/** "Play entrance sounds" switched off. */
export const EntranceSoundsOff = () => <Section entranceSoundsOn={false} />;

/** A browser without `setSinkId` (Safari, Firefox): no Speakers picker. */
export const NoOutputSupport = () => <Section outputSupported={false} />;

/** Voice activity: the sensitivity slider, and the meter's threshold marker. */
export const VoiceActivity = () => <Section inputMode="voice_activity" micTesting micLevel={46} />;

/** Push to talk: the key and its recorder instead of sensitivity. */
export const PushToTalk = () => <Section inputMode="push_to_talk" pushToTalkKeyDisplay="V" />;

/** The recorder waiting for a key; Escape cancels. */
export const RecordingKey = () => (
  <Section inputMode="push_to_talk" pushToTalkKeyDisplay="V" capturingKey />
);

/** The microphone test running: Stop, the live meter and its sensitivity mark. */
export const MicTestRunning = () => <Section micTesting micLevel={46} />;

/** A camera that could not be opened: why the preview is empty. */
export const CameraFailed = () => <Section previewCamera cameraFailed />;

/** The camera preview switch on: the 16:9 tile, before the first frame. */
export const CameraPreviewOn = () => <Section previewCamera />;

/** In a call, the meter is what the call publishes; there is no test to start. */
export const InCall = () => <Section inCall micLevel={62} />;

/** A phone: the input mode options stack, and the section fills the content pane. */
export const Phone = () => <Section />;
Phone.meta = { viewports: ['phone'] };

/** A phone in push-to-talk mode, the key row wrapping. */
export const PhonePushToTalk = () => <Section inputMode="push_to_talk" pushToTalkKeyDisplay="V" />;
PhonePushToTalk.meta = { viewports: ['phone'] };

const LONG = 'Microphone Array (Realtek High Definition Audio(SST) with Extremely Long Vendor Suffix 0123456789)';

/** Long, unbroken device names truncate inside their selects. */
export const LongDeviceNames = () => (
  <Section
    inputs={[{ deviceId: 'mic-1', label: LONG }]}
    outputs={[{ deviceId: 'speaker-1', label: LONG.replace('Microphone', 'Speakers') }]}
    cameras={[{ deviceId: 'camera-1', label: LONG.replace('Microphone Array', 'Integrated Camera') }]}
  />
);
