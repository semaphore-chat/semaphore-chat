/**
 * Settings > Voice & video (C4 U1b): the call's devices (through the shared
 * `useCallDevices`), a microphone test, input mode with its sensitivity or push-to-talk key, audio processing,
 * microphone quality, and a camera preview. Every preference goes through `useVoiceSettingsPrefs` (the same
 * store and the same `useVoiceSettings` the call reads), so a change here is the value the call uses.
 *
 * Nothing opens a device on mount. The microphone test asks for audio only while it runs; in a call it reads the
 * published microphone's level instead (`useMicLevel`), never a second capture. The camera preview asks for video
 * only while its switch is on, and stops when it goes off or the section leaves.
 */
import { useCallback, useEffect, useMemo, useState, type JSX } from 'react';
import {
  Alert,
  Button,
  Icon,
  KeyCap,
  LevelMeter,
  MediaTile,
  RadioGroup,
  SelectField,
  Slider,
  Stack,
  Switch,
  Text,
  useWidthRange,
  type SelectOption,
} from '../../../../kit';
import { useCameraPreview } from '../../../../data/cameraPreview';
import { useCallDevices, type CallDevice, type CallDevicesSelection } from '../../../../data/callDevices';
import { useMicLevel } from '../../../../data/micLevel';
import { useMicTest } from '../../../../data/micTest';
import { useVoiceSettingsPrefs } from '../../../../data/voiceSettingsPrefs';
import { useVoiceConnection } from '../../../../hooks/useVoiceConnection';
import type { VoiceInputMode } from '../../../../hooks/useVoiceSettings';
import {
  isMicQuality,
  MIC_QUALITY_OPTIONS,
  MIC_QUALITY_ORDER,
  type MicQuality,
} from '../../../../utils/voiceQuality';
import { SectionHeading, SettingsGroup } from './parts';

const DISCONNECTED = 'Previously selected device (disconnected)';

/** The stage's quick panel helper, for the settings page: plus the chosen device when it has gone. */
function optionsFor(devices: readonly CallDevice[], selected: string | null): SelectOption[] {
  const options: SelectOption[] = devices.map((device) => ({ value: device.deviceId, label: device.label }));
  if (selected !== null && selected !== 'default' && !devices.some((device) => device.deviceId === selected)) {
    options.unshift({ value: selected, label: DISCONNECTED, disabled: true });
  }
  return options;
}

export interface VoiceVideoSectionViewProps {
  inputs: readonly CallDevice[];
  outputs: readonly CallDevice[];
  cameras: readonly CallDevice[];
  selected: CallDevicesSelection;
  outputSupported: boolean;
  /** The browser shows device names (the microphone has been granted). */
  labelled: boolean;
  onAllowMicrophone(): void;
  onSelectInput(deviceId: string): void;
  onSelectOutput(deviceId: string): void;
  onSelectCamera(deviceId: string): void;
  /** You are in a call: the microphone level comes from what the call publishes. */
  inCall: boolean;
  micTesting: boolean;
  /** The meter's level, 0–100. */
  micLevel: number;
  micTestFailed: boolean;
  onToggleMicTest(): void;
  inputMode: VoiceInputMode;
  pushToTalkKeyDisplay: string;
  voiceActivityThreshold: number;
  capturingKey: boolean;
  onToggleKeyCapture(): void;
  onSetInputMode(mode: VoiceInputMode): void;
  onSetVoiceActivityThreshold(threshold: number): void;
  echoCancellation: boolean;
  noiseSuppression: boolean;
  autoGainControl: boolean;
  voiceIsolation: boolean;
  onSetEchoCancellation(enabled: boolean): void;
  onSetNoiseSuppression(enabled: boolean): void;
  onSetAutoGainControl(enabled: boolean): void;
  onSetVoiceIsolation(enabled: boolean): void;
  micQuality: MicQuality;
  onSetMicQuality(quality: MicQuality): void;
  soundboardVolume: number;
  onSetSoundboardVolume(volume: number): void;
  entranceSoundsOn: boolean;
  onSetEntranceSoundsOn(enabled: boolean): void;
  previewCamera: boolean;
  onToggleCameraPreview(): void;
  /** The preview's capture, once the camera answers. */
  cameraStream: MediaStream | null;
  cameraFailed: boolean;
}

const INPUT_MODE_OPTIONS = [
  { value: 'voice_activity', label: 'Voice activity', description: 'Your microphone opens when you speak.' },
  { value: 'push_to_talk', label: 'Push to talk', description: 'Hold your key to transmit audio.' },
];

const QUALITY_OPTIONS: SelectOption[] = MIC_QUALITY_ORDER.map((quality) => ({
  value: quality,
  label: MIC_QUALITY_OPTIONS[quality].label,
}));

export function VoiceVideoSectionView({
  inputs,
  outputs,
  cameras,
  selected,
  outputSupported,
  labelled,
  onAllowMicrophone,
  onSelectInput,
  onSelectOutput,
  onSelectCamera,
  inCall,
  micTesting,
  micLevel,
  micTestFailed,
  onToggleMicTest,
  inputMode,
  pushToTalkKeyDisplay,
  voiceActivityThreshold,
  capturingKey,
  onToggleKeyCapture,
  onSetInputMode,
  onSetVoiceActivityThreshold,
  echoCancellation,
  noiseSuppression,
  autoGainControl,
  voiceIsolation,
  onSetEchoCancellation,
  onSetNoiseSuppression,
  onSetAutoGainControl,
  onSetVoiceIsolation,
  micQuality,
  onSetMicQuality,
  soundboardVolume,
  onSetSoundboardVolume,
  entranceSoundsOn,
  onSetEntranceSoundsOn,
  previewCamera,
  onToggleCameraPreview,
  cameraStream,
  cameraFailed,
}: VoiceVideoSectionViewProps): JSX.Element {
  const phone = useWidthRange() === 'phone';
  const threshold = inputMode === 'voice_activity' ? voiceActivityThreshold : undefined;
  const attachCamera = useCallback(
    (element: HTMLVideoElement | null) => {
      if (element === null) return;
      element.srcObject = cameraStream;
      // jsdom's play() returns nothing; a browser's returns a promise we do not wait on.
      if (typeof element.play === 'function') void Promise.resolve(element.play()).catch(() => undefined);
    },
    [cameraStream],
  );

  return (
    <Stack gap="lg">
      <SectionHeading
        title="Voice & video"
        description="Choose your devices, check your microphone and camera, and set how your voice is sent."
      />
      <SettingsGroup title="Devices">
        {!labelled && (
          <Stack gap="sm" align="start">
            <Text variant="meta" tone="secondary">
              The browser hides device names until you allow the microphone. That is all this asks for.
            </Text>
            <Button variant="soft" startIcon={<Icon name="Mic" size="sm" />} onClick={onAllowMicrophone}>
              Allow microphone
            </Button>
          </Stack>
        )}
        <SelectField
          label="Microphone"
          value={selected.input ?? ''}
          placeholder="System default"
          options={optionsFor(inputs, selected.input)}
          onChange={onSelectInput}
        />
        {outputSupported && (
          <SelectField
            label="Speakers"
            value={selected.output ?? ''}
            placeholder="System default"
            options={optionsFor(outputs, selected.output)}
            onChange={onSelectOutput}
          />
        )}
        <SelectField
          label="Camera"
          value={selected.camera ?? ''}
          placeholder="System default"
          options={optionsFor(cameras, selected.camera)}
          onChange={onSelectCamera}
        />
      </SettingsGroup>

      <SettingsGroup title="Microphone test">
        {inCall ? (
          <Stack gap="sm">
            <Text variant="meta" tone="secondary">
              This call is sending your microphone; this is its level.
            </Text>
            <LevelMeter label="Microphone level" value={micLevel} threshold={threshold} thresholdLabel="sensitivity" />
          </Stack>
        ) : (
          <Stack gap="sm" align="start">
            <Button variant="soft" startIcon={<Icon name="Mic" size="sm" />} onClick={onToggleMicTest}>
              {micTesting ? 'Stop microphone test' : 'Test microphone'}
            </Button>
            {micTesting && (
              <LevelMeter label="Microphone level" value={micLevel} threshold={threshold} thresholdLabel="sensitivity" />
            )}
            {micTestFailed && (
              <Alert severity="danger">
                Couldn&apos;t open your microphone. Check the browser&apos;s permission and try again.
              </Alert>
            )}
            {!micTesting && !micTestFailed && (
              <Text variant="meta" tone="secondary">
                The test opens your microphone only while it runs.
              </Text>
            )}
          </Stack>
        )}
      </SettingsGroup>

      <SettingsGroup title="Input mode">
        <RadioGroup
          label="Input mode"
          labelHidden
          orientation={phone ? 'vertical' : 'horizontal'}
          value={inputMode}
          onChange={(value) => onSetInputMode(value as VoiceInputMode)}
          options={INPUT_MODE_OPTIONS}
        />
        {inputMode === 'voice_activity' ? (
          <Stack gap="xs">
            <Slider
              label="Sensitivity"
              value={100 - voiceActivityThreshold}
              onChange={(value) => onSetVoiceActivityThreshold(100 - value)}
              min={0}
              max={100}
              formatValue={(value) => `${value}%`}
            />
            <Text variant="meta" tone="secondary">
              The marker on the meter shows where your voice starts transmitting.
            </Text>
          </Stack>
        ) : (
          <Stack gap="sm">
            <Text variant="name" as="h4">
              Push-to-talk key
            </Text>
            <Stack direction="row" gap="sm" wrap>
              <KeyCap>{capturingKey ? 'Press a key…' : pushToTalkKeyDisplay}</KeyCap>
              <Button variant="soft" onClick={onToggleKeyCapture}>
                {capturingKey ? 'Cancel' : 'Change key'}
              </Button>
            </Stack>
            <Text variant="meta" tone="secondary">
              {capturingKey ? 'Press a key to set it. Escape cancels.' : 'Hold this key to transmit; release it to stop.'}
            </Text>
          </Stack>
        )}
      </SettingsGroup>

      <SettingsGroup title="Processing">
        <Switch
          checked={echoCancellation}
          onChange={onSetEchoCancellation}
          label="Echo cancellation"
          description="Reduces echo from your speakers."
        />
        <Switch
          checked={noiseSuppression}
          onChange={onSetNoiseSuppression}
          label="Noise suppression"
          description="Filters out steady background noise."
        />
        <Switch
          checked={autoGainControl}
          onChange={onSetAutoGainControl}
          label="Auto gain control"
          description="Keeps your microphone's volume steady."
        />
        <Switch
          checked={voiceIsolation}
          onChange={onSetVoiceIsolation}
          label="Voice isolation"
          description="Experimental: uses AI to separate your voice from other sounds."
        />
        <Text variant="meta" tone="secondary">
          Changes take effect the next time you join a voice channel.
        </Text>
      </SettingsGroup>

      <SettingsGroup title="Microphone quality">
        <SelectField
          label="Microphone quality"
          value={micQuality}
          options={QUALITY_OPTIONS}
          onChange={(value) => {
            if (isMicQuality(value)) onSetMicQuality(value);
          }}
          helper={`${MIC_QUALITY_OPTIONS[micQuality].description} Applies the next time you join voice. A voice channel with its own bitrate uses that rate instead.`}
        />
      </SettingsGroup>

      <SettingsGroup title="Soundboard">
        <Slider
          label="Soundboard volume"
          value={soundboardVolume}
          min={0}
          max={100}
          onChange={onSetSoundboardVolume}
          formatValue={(value) => (value === 0 ? 'Off' : `${value}%`)}
        />
        <Switch
          checked={entranceSoundsOn}
          onChange={onSetEntranceSoundsOn}
          label="Play entrance sounds"
          description={'Sounds people picked for when they join. To silence one person, use "Mute soundboard" in their menu.'}
        />
      </SettingsGroup>

      <SettingsGroup title="Video">
        <Switch
          checked={previewCamera}
          onChange={onToggleCameraPreview}
          label="Preview camera"
          description="Opens your camera only while this is on."
        />
        {previewCamera &&
          (cameraFailed ? (
            <Alert severity="danger">
              Couldn&apos;t open your camera. Check the browser&apos;s permission and try again.
            </Alert>
          ) : (
            <MediaTile
              kind="camera"
              label="Camera preview"
              mirrored
              videoRef={cameraStream === null ? undefined : attachCamera}
            />
          ))}
      </SettingsGroup>
    </Stack>
  );
}

export function VoiceVideoSection(): JSX.Element {
  const prefs = useVoiceSettingsPrefs();
  const devices = useCallDevices();
  const { state } = useVoiceConnection();
  const inCall = state.isConnected;
  const [micTesting, setMicTesting] = useState(false);
  const [capturingKey, setCapturingKey] = useState(false);
  const [previewCamera, setPreviewCamera] = useState(false);

  // A call takes the microphone test over: its own published mic feeds the meter, and nothing captures twice.
  useEffect(() => {
    if (inCall) setMicTesting(false);
  }, [inCall]);

  const audioConstraints = useMemo<MediaStreamConstraints['audio']>(
    () => (devices.selected.input === null ? true : { deviceId: { exact: devices.selected.input } }),
    [devices.selected.input],
  );
  const test = useMicTest(micTesting && !inCall, audioConstraints);
  const liveLevel = useMicLevel(inCall);
  const preview = useCameraPreview(previewCamera, devices.selected.camera);

  const { setPushToTalkKey } = prefs;
  useEffect(() => {
    if (!capturingKey) return;
    // Capture, and stop the event there: the kit's Escape chain listens on the document in the bubble phase, and
    // the shortcuts and push-to-talk engines on the window, so none of them may see a key the recorder takes.
    const onKeyDown = (event: KeyboardEvent) => {
      event.preventDefault();
      event.stopPropagation();
      event.stopImmediatePropagation();
      if (event.key === 'Escape') {
        setCapturingKey(false);
        return;
      }
      // A modifier on its own is not the key: wait for the one it modifies.
      if (['Shift', 'Control', 'Alt', 'Meta'].includes(event.key)) return;
      setPushToTalkKey(event);
      setCapturingKey(false);
    };
    const onBlur = () => setCapturingKey(false);
    window.addEventListener('keydown', onKeyDown, true);
    window.addEventListener('blur', onBlur);
    return () => {
      window.removeEventListener('keydown', onKeyDown, true);
      window.removeEventListener('blur', onBlur);
    };
  }, [capturingKey, setPushToTalkKey]);

  return (
    <VoiceVideoSectionView
      inputs={devices.inputs}
      outputs={devices.outputs}
      cameras={devices.cameras}
      selected={devices.selected}
      outputSupported={devices.outputSupported}
      labelled={devices.labelled}
      onAllowMicrophone={() => void devices.allowMicrophone()}
      onSelectInput={devices.switchInput}
      onSelectOutput={devices.switchOutput}
      onSelectCamera={devices.switchCamera}
      inCall={inCall}
      micTesting={micTesting}
      micLevel={inCall ? liveLevel : test.level}
      micTestFailed={test.failed}
      onToggleMicTest={() => setMicTesting((testing) => !testing)}
      inputMode={prefs.inputMode}
      pushToTalkKeyDisplay={prefs.pushToTalkKeyDisplay}
      voiceActivityThreshold={prefs.voiceActivityThreshold}
      capturingKey={capturingKey}
      onToggleKeyCapture={() => setCapturingKey((capturing) => !capturing)}
      onSetInputMode={prefs.setInputMode}
      onSetVoiceActivityThreshold={prefs.setVoiceActivityThreshold}
      echoCancellation={prefs.echoCancellation}
      noiseSuppression={prefs.noiseSuppression}
      autoGainControl={prefs.autoGainControl}
      voiceIsolation={prefs.voiceIsolation}
      onSetEchoCancellation={prefs.setEchoCancellation}
      onSetNoiseSuppression={prefs.setNoiseSuppression}
      onSetAutoGainControl={prefs.setAutoGainControl}
      onSetVoiceIsolation={prefs.setVoiceIsolation}
      micQuality={prefs.micQuality}
      onSetMicQuality={prefs.setMicQuality}
      soundboardVolume={prefs.soundboardVolume}
      onSetSoundboardVolume={prefs.setSoundboardVolume}
      entranceSoundsOn={prefs.entranceSoundsOn}
      onSetEntranceSoundsOn={prefs.setEntranceSoundsOn}
      previewCamera={previewCamera}
      onToggleCameraPreview={() => setPreviewCamera((previewing) => !previewing)}
      cameraStream={preview.stream}
      cameraFailed={preview.failed}
    />
  );
}
