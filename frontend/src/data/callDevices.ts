/**
 * The call's devices — microphones, speakers and cameras — and the call's own selected ones, for the stage's voice
 * settings (C4 V2c). The list is the browser's (`enumerateDevices`, re-read when a device is plugged or unplugged);
 * the selection is the voice state's, and switching goes through the voice connection's classic actions
 * (`switchAudioInputDevice` and its output/video siblings), so a switch swaps the live capture track as the classic
 * settings do.
 *
 * Nothing here opens a device on its own: `useDeviceSettings` (the classic panel's hook) calls getUserMedia for audio
 * AND video on mount, which would ask for the camera just because someone opened settings in a call. Instead, labels
 * stay hidden until the browser has been granted the microphone, and `allowMicrophone` asks for the microphone — and
 * only the microphone — on a press, stops the tracks it got at once (labels stay readable), and lists again.
 *
 * Headless: no UI imports (see the `src/data` lint block in eslint.config.js).
 */
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { useVoiceConnection } from '../hooks/useVoiceConnection';
import { getCachedItem, setCachedItem } from '../utils/storage';
import { logger } from '../utils/logger';

/** One device, as the pickers list it: what to choose it by, and what it is called. */
export interface CallDevice {
  deviceId: string;
  label: string;
}

export interface CallDevicesSelection {
  /** The voice state's ids; null before a device was chosen in this call. */
  input: string | null;
  output: string | null;
  camera: string | null;
}

export interface CallDevices {
  inputs: CallDevice[];
  outputs: CallDevice[];
  cameras: CallDevice[];
  selected: CallDevicesSelection;
  /** The browser can move playback to a chosen output (`HTMLMediaElement.setSinkId`). */
  outputSupported: boolean;
  /** The browser shows device names (the microphone has been granted); false means labels are hidden. */
  labelled: boolean;
  /** Ask for the microphone (only) on a press, so labels appear; the tracks are stopped at once. */
  allowMicrophone(): Promise<void>;
  switchInput(deviceId: string): void;
  switchOutput(deviceId: string): void;
  switchCamera(deviceId: string): void;
}

/** The device preferences the old page (`useDeviceSettings`) and the voice actions read and write. */
const DEVICE_PREFERENCES_KEY = 'semaphore_device_preferences';

interface DevicePreferences {
  audioInputDeviceId?: string;
  audioOutputDeviceId?: string;
  videoInputDeviceId?: string;
}

function readPreferences(): DevicePreferences {
  return getCachedItem<DevicePreferences>(DEVICE_PREFERENCES_KEY) ?? {};
}

/** "default" is the old page's default choice; the pickers show it as "System default" (no value). */
function chosen(deviceId: string | undefined): string | null {
  return deviceId === undefined || deviceId === 'default' ? null : deviceId;
}

/** What a device is called when the browser hides its label (before the microphone is granted). */
const KIND_NAME: Record<MediaDeviceKind, string> = {
  audioinput: 'Microphone',
  audiooutput: 'Speakers',
  videoinput: 'Camera',
};

function mediaDevices(): MediaDevices | null {
  if (typeof navigator === 'undefined') return null;
  const devices = navigator.mediaDevices;
  return devices !== undefined && typeof devices.enumerateDevices === 'function' ? devices : null;
}

interface SinkCapableMediaElement {
  setSinkId?: (deviceId: string) => Promise<void>;
}

/** `setSinkId` exists in browsers that can pick a speaker; absent (Safari, Firefox) there is nothing to offer. */
function sinksSupported(): boolean {
  if (typeof HTMLMediaElement === 'undefined') return false;
  // The DOM lib this repo targets does not declare setSinkId; the cast is the browser's own method.
  const prototype = HTMLMediaElement.prototype as SinkCapableMediaElement;
  return typeof prototype.setSinkId === 'function';
}

/** A kind's devices, with a name even while the browser hides the real ones. */
function ofKind(devices: readonly MediaDeviceInfo[], kind: MediaDeviceKind): CallDevice[] {
  return devices
    .filter((device) => device.kind === kind && device.deviceId !== '')
    .map((device, index) => ({
      deviceId: device.deviceId,
      label: device.label.trim() || `${KIND_NAME[kind]} ${index + 1}`,
    }));
}

function switched(what: string, action: (deviceId: string) => Promise<unknown>, deviceId: string): void {
  action(deviceId).catch((error: unknown) => logger.warn(`[Voice] Device settings: ${what} failed:`, error));
}

export function useCallDevices(): CallDevices {
  const { state, actions } = useVoiceConnection();
  const [devices, setDevices] = useState<MediaDeviceInfo[]>([]);
  // Outside a call the voice state has no selection; the old page's saved devices stand in until a call switches.
  const [preferences, setPreferences] = useState<DevicePreferences>(readPreferences);

  const refresh = useCallback(async () => {
    const md = mediaDevices();
    if (md === null) return;
    try {
      setDevices(await md.enumerateDevices());
    } catch (error) {
      logger.warn('[Voice] Device settings: listing devices failed:', error);
    }
  }, []);

  useEffect(() => {
    const md = mediaDevices();
    if (md === null) return;
    const onChange = () => void refresh();
    md.addEventListener('devicechange', onChange);
    void refresh();
    return () => md.removeEventListener('devicechange', onChange);
  }, [refresh]);

  const allowMicrophone = useCallback(async () => {
    const md = mediaDevices();
    if (md === null) return;
    try {
      const stream = await md.getUserMedia({ audio: true });
      // The labels outlive the tracks: nothing of this capture is kept, and the call's own mic is untouched.
      for (const track of stream.getTracks()) track.stop();
    } catch (error) {
      logger.warn('[Voice] Device settings: microphone permission was not granted:', error);
    }
    await refresh();
  }, [refresh]);

  // Labels come from the browser, not the fallback names: empty labels mean the microphone is not granted.
  const labelled = useMemo(() => devices.some((device) => device.label.trim() !== ''), [devices]);
  const inputs = useMemo(() => ofKind(devices, 'audioinput'), [devices]);
  const outputs = useMemo(() => ofKind(devices, 'audiooutput'), [devices]);
  const cameras = useMemo(() => ofKind(devices, 'videoinput'), [devices]);
  // A call's selection outlives the call in the voice state: outside one the saved device is what was chosen.
  const connected = state.isConnected;
  const selected = useMemo<CallDevicesSelection>(
    () => ({
      input: connected
        ? (state.selectedAudioInputId ?? chosen(preferences.audioInputDeviceId))
        : chosen(preferences.audioInputDeviceId),
      output: connected
        ? (state.selectedAudioOutputId ?? chosen(preferences.audioOutputDeviceId))
        : chosen(preferences.audioOutputDeviceId),
      camera: connected
        ? (state.selectedVideoInputId ?? chosen(preferences.videoInputDeviceId))
        : chosen(preferences.videoInputDeviceId),
    }),
    [
      connected,
      state.selectedAudioInputId,
      state.selectedAudioOutputId,
      state.selectedVideoInputId,
      preferences.audioInputDeviceId,
      preferences.audioOutputDeviceId,
      preferences.videoInputDeviceId,
    ],
  );

  // Back outside a call, show what was saved since this mount (the classic page saves there too), not the call's.
  const wasConnected = useRef(connected);
  useEffect(() => {
    if (wasConnected.current && !connected) setPreferences(readPreferences());
    wasConnected.current = connected;
  }, [connected]);

  /** Outside a call there is no room to switch, so the choice is saved for the next one (the old page's store). */
  const remember = useCallback((patch: DevicePreferences): void => {
    const next = { ...readPreferences(), ...patch };
    setCachedItem(DEVICE_PREFERENCES_KEY, next);
    setPreferences(next);
  }, []);

  const { switchAudioInputDevice, switchAudioOutputDevice, switchVideoInputDevice } = actions;
  const switchInput = useCallback(
    (deviceId: string) => {
      if (connected) switched('switch microphone', switchAudioInputDevice, deviceId);
      else remember({ audioInputDeviceId: deviceId });
    },
    [connected, remember, switchAudioInputDevice],
  );
  const switchOutput = useCallback(
    (deviceId: string) => {
      if (connected) switched('switch speakers', switchAudioOutputDevice, deviceId);
      else remember({ audioOutputDeviceId: deviceId });
    },
    [connected, remember, switchAudioOutputDevice],
  );
  const switchCamera = useCallback(
    (deviceId: string) => {
      if (connected) switched('switch camera', switchVideoInputDevice, deviceId);
      else remember({ videoInputDeviceId: deviceId });
    },
    [connected, remember, switchVideoInputDevice],
  );

  return {
    inputs,
    outputs,
    cameras,
    selected,
    outputSupported: sinksSupported(),
    labelled,
    allowMicrophone,
    switchInput,
    switchOutput,
    switchCamera,
  };
}
