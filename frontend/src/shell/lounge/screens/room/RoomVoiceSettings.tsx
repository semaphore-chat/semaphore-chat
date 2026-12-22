/**
 * Voice settings on the stage (C4 V2c): the call's microphone, speakers and camera as kit SelectFields, a microphone
 * level meter, and the way to the full Voice & video settings for everything else. Opened from the stage's cog (a Popover beside
 * it) or from the More Sheet on a phone; `RoomControls` owns both.
 *
 * `RoomVoiceSettingsView` is the arrangement (stories and tests feed it devices and a level); `RoomVoiceSettings`
 * reads them: `useCallDevices` (the browser's list and the call's selection, never a getUserMedia on mount),
 * `useMicLevel` (the published mic track, only while the overlay is open) and `useVoiceSettings` (the voice-activity
 * threshold the meter marks).
 *
 * Speakers show only where the browser can move playback (`setSinkId`), and the camera only where the call may use
 * video — the same rule as the camera button. Without the microphone's permission the browser hides every label, so
 * a line and an "Allow microphone" press take their place. A listen-only call (no SPEAK permission) has no meter: you
 * are not transmitting.
 */
import type { JSX } from 'react';
import { useNavigate } from 'react-router-dom';
import { Button, Icon, LevelMeter, ListRow, SelectField, Slider, Stack, Text, type SelectOption } from '../../../../kit';
import { useCallDevices, type CallDevice, type CallDevicesSelection } from '../../../../data/callDevices';
import { useMicLevel } from '../../../../data/micLevel';
import { useVoicePublishPermissions } from '../../../../hooks/useVoicePublishPermissions';
import { useVoice, VoiceSessionType } from '../../../../contexts/VoiceContext';
import { useVoiceSettings } from '../../../../hooks/useVoiceSettings';
import { CLASSIC_VOICE_SETTINGS_PATH } from '../settings/sections';

/** At least the classic panel's 320 px (20rem) in a Popover; in a Sheet it fills the Sheet's width. */
const PANEL_WIDTH = { minWidth: '20rem', maxWidth: '100%' } as const;

const DISCONNECTED = 'Previously selected device (disconnected)';

/**
 * A picker's options, plus the classic settings' entry for a device that was chosen and is gone (unplugged): the
 * field then shows it, disabled, instead of an empty name.
 */
export function deviceOptions(devices: readonly CallDevice[], selected: string | null): SelectOption[] {
  const options: SelectOption[] = devices.map((device) => ({ value: device.deviceId, label: device.label }));
  if (selected !== null && selected !== 'default' && !devices.some((device) => device.deviceId === selected)) {
    options.unshift({ value: selected, label: DISCONNECTED, disabled: true });
  }
  return options;
}

export interface RoomVoiceSettingsViewProps {
  inputs: readonly CallDevice[];
  outputs: readonly CallDevice[];
  cameras: readonly CallDevice[];
  selected: CallDevicesSelection;
  outputSupported: boolean;
  /** The browser shows device names (the microphone has been granted). */
  labelled: boolean;
  /** The call is connected: a picker changes it live. */
  connected: boolean;
  /** You may use video here: the camera picker shows. */
  camera: boolean;
  /** You may speak here: the level meter shows. */
  canSpeak: boolean;
  /** The published mic's level, 0–100. */
  micLevel: number;
  /** The voice-activity threshold in the meter's scale; undefined outside voice-activity mode. */
  threshold?: number;
  onAllowMicrophone(): void;
  onSelectInput(deviceId: string): void;
  onSelectOutput(deviceId: string): void;
  onSelectCamera(deviceId: string): void;
  /** Absent in a DM call: there is no soundboard. */
  soundboardVolume?: number;
  onSetSoundboardVolume?(volume: number): void;
  onMoreSettings(): void;
}

export function RoomVoiceSettingsView({
  inputs,
  outputs,
  cameras,
  selected,
  outputSupported,
  labelled,
  connected,
  camera,
  canSpeak,
  micLevel,
  threshold,
  onAllowMicrophone,
  onSelectInput,
  onSelectOutput,
  onSelectCamera,
  soundboardVolume,
  onSetSoundboardVolume,
  onMoreSettings,
}: RoomVoiceSettingsViewProps): JSX.Element {
  return (
    <div style={PANEL_WIDTH}>
      <Stack gap="md">
        {!labelled && (
          <Stack gap="sm">
            <Text variant="meta" tone="secondary">
              The browser hides device names until you allow the microphone. That is all this asks for.
            </Text>
            <Button variant="soft" size="sm" onClick={onAllowMicrophone}>
              Allow microphone
            </Button>
          </Stack>
        )}
        <SelectField
          label="Microphone"
          value={selected.input ?? ''}
          placeholder="System default"
          options={deviceOptions(inputs, selected.input)}
          disabled={!connected}
          onChange={onSelectInput}
        />
        {outputSupported && (
          <SelectField
            label="Speakers"
            value={selected.output ?? ''}
            placeholder="System default"
            options={deviceOptions(outputs, selected.output)}
            disabled={!connected}
            onChange={onSelectOutput}
          />
        )}
        {camera && (
          <SelectField
            label="Camera"
            value={selected.camera ?? ''}
            placeholder="System default"
            options={deviceOptions(cameras, selected.camera)}
            disabled={!connected}
            onChange={onSelectCamera}
          />
        )}
        {canSpeak && (
          <Stack gap="xs">
            <Text variant="meta" tone="secondary">
              Microphone level
            </Text>
            <LevelMeter
              label="Microphone level"
              value={micLevel}
              threshold={threshold}
              thresholdLabel="sensitivity"
            />
          </Stack>
        )}
        {soundboardVolume !== undefined && onSetSoundboardVolume && (
          <Slider
            label="Soundboard volume"
            value={soundboardVolume}
            min={0}
            max={100}
            onChange={onSetSoundboardVolume}
            formatValue={(value) => (value === 0 ? 'Off' : `${value}%`)}
          />
        )}
        <ListRow
          primary="More voice settings"
          leading={<Icon name="Settings" size="md" tone="secondary" />}
          trailing={<Icon name="ExternalLink" size="sm" tone="secondary" />}
          onClick={onMoreSettings}
        />
      </Stack>
    </div>
  );
}

export interface RoomVoiceSettingsProps {
  /** The overlay is open: the meter measures then, and not before. */
  open: boolean;
  /** The call is connected: a picker changes it live. */
  connected: boolean;
  /** You may use video here: the camera picker shows. */
  camera: boolean;
}

export function RoomVoiceSettings({ open, connected, camera }: RoomVoiceSettingsProps): JSX.Element {
  const navigate = useNavigate();
  const devices = useCallDevices();
  const { canSpeak } = useVoicePublishPermissions();
  const { inputMode, voiceActivityThreshold, soundboardVolume, setSoundboardVolume } = useVoiceSettings();
  const inChannel = useVoice().contextType === VoiceSessionType.Channel;
  const micLevel = useMicLevel(open && canSpeak);
  return (
    <RoomVoiceSettingsView
      inputs={devices.inputs}
      outputs={devices.outputs}
      cameras={devices.cameras}
      selected={devices.selected}
      outputSupported={devices.outputSupported}
      labelled={devices.labelled}
      connected={connected}
      camera={camera}
      canSpeak={canSpeak}
      micLevel={micLevel}
      threshold={inputMode === 'voice_activity' ? voiceActivityThreshold : undefined}
      onAllowMicrophone={() => void devices.allowMicrophone()}
      onSelectInput={devices.switchInput}
      onSelectOutput={devices.switchOutput}
      onSelectCamera={devices.switchCamera}
      soundboardVolume={inChannel ? soundboardVolume : undefined}
      onSetSoundboardVolume={setSoundboardVolume}
      onMoreSettings={() => void navigate(CLASSIC_VOICE_SETTINGS_PATH)}
    />
  );
}
