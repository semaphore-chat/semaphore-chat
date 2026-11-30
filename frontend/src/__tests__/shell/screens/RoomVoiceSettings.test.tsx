/**
 * The stage's voice settings panel (`RoomVoiceSettingsView`): the device pickers (speakers only where supported,
 * the camera only where the call may use video), the permission line and Allow microphone, the microphone meter with
 * its sensitivity mark, the way to the classic settings, and a disconnected previous device.
 */
import { describe, expect, it, vi } from 'vitest';
import { screen } from '@testing-library/react';
import {
  RoomVoiceSettingsView,
  deviceOptions,
  type RoomVoiceSettingsViewProps,
} from '../../../shell/lounge/screens/room/RoomVoiceSettings';
import type { CallDevice } from '../../../data/callDevices';
import { renderWithKit } from '../../test-utils/renderWithKit';

const MIC: CallDevice = { deviceId: 'mic-1', label: 'Fake Audio Input 1' };
const MIC_2: CallDevice = { deviceId: 'mic-2', label: 'Fake Audio Input 2' };
const SPEAKERS: CallDevice = { deviceId: 'spk-1', label: 'Fake Audio Output 1' };
const SPEAKERS_2: CallDevice = { deviceId: 'spk-2', label: 'Fake Audio Output 2' };
const CAMERA: CallDevice = { deviceId: 'cam-1', label: 'Fake Video Input 1' };


function setup(extra: Partial<RoomVoiceSettingsViewProps> = {}) {
  const onSelectInput = vi.fn();
  const onSelectOutput = vi.fn();
  const onSelectCamera = vi.fn();
  const onAllowMicrophone = vi.fn();
  const onMoreSettings = vi.fn();
  const result = renderWithKit(
    <RoomVoiceSettingsView
      inputs={[MIC, MIC_2]}
      outputs={[SPEAKERS, SPEAKERS_2]}
      cameras={[CAMERA]}
      selected={{ input: 'mic-1', output: 'spk-1', camera: 'cam-1' }}
      outputSupported
      labelled
      connected
      camera
      canSpeak
      micLevel={40}
      threshold={10}
      onAllowMicrophone={onAllowMicrophone}
      onSelectInput={onSelectInput}
      onSelectOutput={onSelectOutput}
      onSelectCamera={onSelectCamera}
      onMoreSettings={onMoreSettings}
      {...extra}
    />,
  );
  return { ...result, onSelectInput, onSelectOutput, onSelectCamera, onAllowMicrophone, onMoreSettings };
}

describe('RoomVoiceSettingsView', () => {
  it('offers Microphone, Speakers and Camera, named by their labels', () => {
    setup();
    expect(screen.getByRole('combobox', { name: 'Microphone' })).toHaveTextContent('Fake Audio Input 1');
    expect(screen.getByRole('combobox', { name: 'Speakers' })).toHaveTextContent('Fake Audio Output 1');
    expect(screen.getByRole('combobox', { name: 'Camera' })).toHaveTextContent('Fake Video Input 1');
  });

  it('hides Speakers without output support', () => {
    setup({ outputSupported: false });
    expect(screen.queryByRole('combobox', { name: 'Speakers' })).toBeNull();
    expect(screen.getByRole('combobox', { name: 'Microphone' })).toBeInTheDocument();
  });

  it('hides the Camera where the call may not use video', () => {
    setup({ camera: false });
    expect(screen.queryByRole('combobox', { name: 'Camera' })).toBeNull();
  });

  it('switches the microphone through its action', async () => {
    const { user, onSelectInput } = setup();
    await user.click(screen.getByRole('combobox', { name: 'Microphone' }));
    await user.click(screen.getByRole('option', { name: 'Fake Audio Input 2' }));
    expect(onSelectInput).toHaveBeenCalledWith('mic-2');
  });

  it('switches the speakers through their action', async () => {
    const { user, onSelectOutput } = setup();
    await user.click(screen.getByRole('combobox', { name: 'Speakers' }));
    await user.click(screen.getByRole('option', { name: 'Fake Audio Output 2' }));
    expect(onSelectOutput).toHaveBeenCalledWith('spk-2');
  });

  it('switches the camera through its action', async () => {
    const { user, onSelectCamera } = setup({ selected: { input: 'mic-1', output: 'spk-1', camera: 'camera-gone' } });
    await user.click(screen.getByRole('combobox', { name: 'Camera' }));
    await user.click(screen.getByRole('option', { name: 'Fake Video Input 1' }));
    expect(onSelectCamera).toHaveBeenCalledWith('cam-1');
  });

  it('disables the pickers unless the call is connected', () => {
    setup({ connected: false });
    for (const name of ['Microphone', 'Speakers', 'Camera']) {
      expect(screen.getByRole('combobox', { name })).toHaveAttribute('aria-disabled', 'true');
    }
  });

  it('shows a disconnected previous device as an option, and keeps it selected', async () => {
    const { user } = setup({ selected: { input: 'mic-gone', output: null, camera: null } });
    const microphone = screen.getByRole('combobox', { name: 'Microphone' });
    expect(microphone).toHaveTextContent('Previously selected device (disconnected)');
    await user.click(microphone);
    const gone = screen.getByRole('option', { name: 'Previously selected device (disconnected)' });
    expect(gone).toHaveAttribute('aria-disabled', 'true');
    expect(screen.getByRole('option', { name: 'Fake Audio Input 1' })).toBeInTheDocument();
  });

  it('lists nothing else for a disconnected device when "default" is selected', () => {
    expect(deviceOptions([MIC], 'default').map((option) => option.label)).toEqual(['Fake Audio Input 1']);
  });

  it('asks for the microphone when the browser hides labels, and says so', async () => {
    const { user, onAllowMicrophone } = setup({ labelled: false });
    expect(screen.getByText(/The browser hides device names/)).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Allow microphone' }));
    expect(onAllowMicrophone).toHaveBeenCalledTimes(1);
  });

  it('shows the microphone level with the sensitivity threshold', () => {
    setup({ micLevel: 42, threshold: 30 });
    const meter = screen.getByRole('meter', { name: 'Microphone level' });
    expect(meter).toHaveAttribute('aria-valuenow', '42');
    expect(meter).toHaveAttribute('aria-valuetext', '42, sensitivity 30');
  });

  it('has no threshold mark outside voice activity', () => {
    setup({ threshold: undefined });
    expect(screen.getByRole('meter', { name: 'Microphone level' })).not.toHaveAttribute('aria-valuetext');
  });

  it('has no meter when you cannot speak here', () => {
    setup({ canSpeak: false });
    expect(screen.queryByRole('meter', { name: 'Microphone level' })).toBeNull();
  });

  it('goes to the classic voice settings', async () => {
    const { user, onMoreSettings } = setup();
    await user.click(screen.getByRole('button', { name: 'More voice settings' }));
    expect(onMoreSettings).toHaveBeenCalledTimes(1);
  });
});
