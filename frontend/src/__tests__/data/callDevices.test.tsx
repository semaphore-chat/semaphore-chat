/**
 * The call's devices (`data/callDevices`): the browser's list and the call's selection, and the promise that opening
 * the settings never asks for a camera — the classic `useDeviceSettings` does, on mount.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, renderHook, waitFor } from '@testing-library/react';

const actions = {
  switchAudioInputDevice: vi.fn(async () => undefined),
  switchAudioOutputDevice: vi.fn(async () => undefined),
  switchVideoInputDevice: vi.fn(async () => undefined),
};
const m = vi.hoisted(() => ({ state: {} as Record<string, unknown> }));

vi.mock('../../hooks/useVoiceConnection', () => ({ useVoiceConnection: () => ({ state: m.state, actions }) }));
vi.mock('../../utils/logger', () => ({
  logger: { dev: vi.fn(), info: vi.fn(), warn: vi.fn(), error: vi.fn(), debug: vi.fn() },
}));

import { useCallDevices } from '../../data/callDevices';

interface FakeInfo {
  deviceId: string;
  kind: MediaDeviceKind;
  label: string;
  groupId: string;
}

const MIC = { deviceId: 'mic-1', kind: 'audioinput', label: 'Fake Audio Input 1', groupId: 'g' } satisfies FakeInfo;
const MIC_2 = { deviceId: 'mic-2', kind: 'audioinput', label: 'Fake Audio Input 2', groupId: 'g' } satisfies FakeInfo;
const SPEAKERS = { deviceId: 'spk-1', kind: 'audiooutput', label: 'Fake Audio Output 1', groupId: 'g' } satisfies FakeInfo;
const CAMERA = { deviceId: 'cam-1', kind: 'videoinput', label: 'Fake Video Input 1', groupId: 'g' } satisfies FakeInfo;

const DEVICES = [MIC, MIC_2, SPEAKERS, CAMERA];

/** The browser's mediaDevices: an EventTarget (devicechange), a device list, and a mic capture on request. */
class FakeMediaDevices extends EventTarget {
  devices: FakeInfo[] = DEVICES;
  tracks = [{ stop: vi.fn() }, { stop: vi.fn() }];
  enumerateDevices = vi.fn(async () => this.devices as unknown as MediaDeviceInfo[]);
  getUserMedia = vi.fn(async () => ({ getTracks: () => this.tracks }) as unknown as MediaStream);
}

let md: FakeMediaDevices;

function setMediaDevices(devices: FakeMediaDevices | undefined): void {
  Object.defineProperty(navigator, 'mediaDevices', { configurable: true, value: devices });
}

beforeEach(() => {
  vi.clearAllMocks();
  localStorage.clear();
  m.state = {
    isConnected: false,
    selectedAudioInputId: null,
    selectedAudioOutputId: null,
    selectedVideoInputId: null,
  };
  md = new FakeMediaDevices();
  setMediaDevices(md);
  Object.defineProperty(HTMLMediaElement.prototype, 'setSinkId', { configurable: true, value: undefined });
});

afterEach(() => {
  setMediaDevices(undefined);
});

describe('useCallDevices', () => {
  it('lists microphones, speakers and cameras, by kind', async () => {
    const { result } = renderHook(() => useCallDevices());
    await waitFor(() => expect(result.current.inputs).toHaveLength(2));
    expect(result.current.inputs.map((device) => device.deviceId)).toEqual(['mic-1', 'mic-2']);
    expect(result.current.outputs.map((device) => device.deviceId)).toEqual(['spk-1']);
    expect(result.current.cameras.map((device) => device.deviceId)).toEqual(['cam-1']);
    expect(result.current.labelled).toBe(true);
    expect(result.current.outputSupported).toBe(false);
  });

  it('never opens a device on mount: no getUserMedia for audio or video', async () => {
    renderHook(() => useCallDevices());
    await waitFor(() => expect(md.enumerateDevices).toHaveBeenCalled());
    expect(md.getUserMedia).not.toHaveBeenCalled();
  });

  it('allowMicrophone asks for the microphone only, stops the tracks, and lists again', async () => {
    const { result } = renderHook(() => useCallDevices());
    await waitFor(() => expect(md.enumerateDevices).toHaveBeenCalledTimes(1));
    await act(async () => result.current.allowMicrophone());
    expect(md.getUserMedia).toHaveBeenCalledTimes(1);
    expect(md.getUserMedia).toHaveBeenCalledWith({ audio: true });
    for (const track of md.tracks) expect(track.stop).toHaveBeenCalledTimes(1);
    expect(md.enumerateDevices).toHaveBeenCalledTimes(2);
  });

  it('lists again when a device is plugged or unplugged, and forgets the listener', async () => {
    const { unmount } = renderHook(() => useCallDevices());
    await waitFor(() => expect(md.enumerateDevices).toHaveBeenCalledTimes(1));
    md.dispatchEvent(new Event('devicechange'));
    await waitFor(() => expect(md.enumerateDevices).toHaveBeenCalledTimes(2));
    unmount();
    md.dispatchEvent(new Event('devicechange'));
    expect(md.enumerateDevices).toHaveBeenCalledTimes(2);
  });

  it('takes the selection from the voice state and switches through the voice connection', async () => {
    m.state = {
      isConnected: true,
      selectedAudioInputId: 'mic-2',
      selectedAudioOutputId: 'spk-1',
      selectedVideoInputId: 'cam-1',
    };
    const { result } = renderHook(() => useCallDevices());
    await waitFor(() => expect(result.current.inputs).toHaveLength(2));
    expect(result.current.selected).toEqual({ input: 'mic-2', output: 'spk-1', camera: 'cam-1' });
    act(() => {
      result.current.switchInput('mic-1');
      result.current.switchOutput('spk-1');
      result.current.switchCamera('cam-1');
    });
    expect(actions.switchAudioInputDevice).toHaveBeenCalledWith('mic-1');
    expect(actions.switchAudioOutputDevice).toHaveBeenCalledWith('spk-1');
    expect(actions.switchVideoInputDevice).toHaveBeenCalledWith('cam-1');
  });

  it('outside a call, saves the choice for the next one in the old page’s store', async () => {
    const { result } = renderHook(() => useCallDevices());
    await waitFor(() => expect(result.current.inputs).toHaveLength(2));
    expect(result.current.selected).toEqual({ input: null, output: null, camera: null });
    act(() => {
      result.current.switchInput('mic-2');
      result.current.switchOutput('spk-1');
      result.current.switchCamera('cam-1');
    });
    expect(actions.switchAudioInputDevice).not.toHaveBeenCalled();
    expect(actions.switchAudioOutputDevice).not.toHaveBeenCalled();
    expect(actions.switchVideoInputDevice).not.toHaveBeenCalled();
    await waitFor(() => expect(result.current.selected).toEqual({ input: 'mic-2', output: 'spk-1', camera: 'cam-1' }));
    expect(JSON.parse(localStorage.getItem('semaphore_device_preferences') ?? '{}')).toMatchObject({
      audioInputDeviceId: 'mic-2',
      audioOutputDeviceId: 'spk-1',
      videoInputDeviceId: 'cam-1',
    });
  });

  it('outside a call shows the saved device, not the selection the last call left in the state', async () => {
    m.state = {
      isConnected: false,
      selectedAudioInputId: 'old-mic',
      selectedAudioOutputId: 'old-speakers',
      selectedVideoInputId: 'old-camera',
    };
    const { result } = renderHook(() => useCallDevices());
    await waitFor(() => expect(result.current.inputs).toHaveLength(2));
    expect(result.current.selected).toEqual({ input: null, output: null, camera: null });
    act(() => result.current.switchInput('mic-2'));
    await waitFor(() => expect(result.current.selected.input).toBe('mic-2'));
    expect(actions.switchAudioInputDevice).not.toHaveBeenCalled();
  });

  it('after a call, re-reads the device saved while it ran', async () => {
    localStorage.setItem('semaphore_device_preferences', JSON.stringify({ audioInputDeviceId: 'mic-1' }));
    m.state = {
      isConnected: true,
      selectedAudioInputId: 'mic-1',
      selectedAudioOutputId: null,
      selectedVideoInputId: null,
    };
    const { result, rerender } = renderHook(() => useCallDevices());
    await waitFor(() => expect(result.current.selected.input).toBe('mic-1'));

    // Saved outside the call (the classic page) while it ran.
    localStorage.setItem('semaphore_device_preferences', JSON.stringify({ audioInputDeviceId: 'mic-2' }));
    m.state = { ...m.state, isConnected: false };
    rerender();
    await waitFor(() => expect(result.current.selected.input).toBe('mic-2'));
  });

  it('is unlabelled while the browser hides names, naming each device by kind instead', async () => {
    md.devices = DEVICES.map((device) => ({ ...device, label: '' }));
    const { result } = renderHook(() => useCallDevices());
    await waitFor(() => expect(result.current.inputs).toHaveLength(2));
    expect(result.current.labelled).toBe(false);
    expect(result.current.inputs.map((device) => device.label)).toEqual(['Microphone 1', 'Microphone 2']);
    expect(result.current.outputs[0].label).toBe('Speakers 1');
    expect(result.current.cameras[0].label).toBe('Camera 1');
  });

  it('reports speaker support from HTMLMediaElement.setSinkId', async () => {
    Object.defineProperty(HTMLMediaElement.prototype, 'setSinkId', { configurable: true, value: vi.fn() });
    const { result } = renderHook(() => useCallDevices());
    expect(result.current.outputSupported).toBe(true);
  });

  it('survives a browser without mediaDevices', () => {
    setMediaDevices(undefined);
    const { result } = renderHook(() => useCallDevices());
    expect(result.current.inputs).toEqual([]);
    expect(result.current.labelled).toBe(false);
  });
});
