/**
 * The user's voice and video preferences, for the settings section (C4 U1b). A headless facade over
 * `useVoiceSettings`, which the call itself also reads: the same `useState` and the same
 * `localStorage` entry, never a copy. Every voice and video value the settings edit is here, with a setter
 * typed for that value (`setEchoCancellation(boolean)` rather than `setAudioProcessing('echoCancellation', …)`).
 *
 * Headless: no UI imports (see the `src/data` lint block in eslint.config.js).
 */
import { useVoiceSettings, type VoiceInputMode, type VoiceSettings } from '../hooks/useVoiceSettings';
import type { MicQuality } from '../utils/voiceQuality';

export interface VoiceSettingsPrefs {
  /** The whole saved object, as the hook returns it. */
  settings: VoiceSettings;
  inputMode: VoiceInputMode;
  pushToTalkKey: string;
  pushToTalkKeyDisplay: string;
  voiceActivityThreshold: number;
  echoCancellation: boolean;
  noiseSuppression: boolean;
  autoGainControl: boolean;
  voiceIsolation: boolean;
  micQuality: MicQuality;
  soundboardVolume: number;
  entranceSoundsOn: boolean;
  setInputMode(mode: VoiceInputMode): void;
  /** The key recorder's handler: a keydown whose `code` is the key. */
  setPushToTalkKey(event: KeyboardEvent): void;
  setVoiceActivityThreshold(threshold: number): void;
  setEchoCancellation(enabled: boolean): void;
  setNoiseSuppression(enabled: boolean): void;
  setAutoGainControl(enabled: boolean): void;
  setVoiceIsolation(enabled: boolean): void;
  setMicQuality(quality: MicQuality): void;
  setSoundboardVolume(volume: number): void;
  setEntranceSoundsOn(enabled: boolean): void;
}

export function useVoiceSettingsPrefs(): VoiceSettingsPrefs {
  const voice = useVoiceSettings();
  return {
    settings: voice.settings,
    inputMode: voice.inputMode,
    pushToTalkKey: voice.pushToTalkKey,
    pushToTalkKeyDisplay: voice.pushToTalkKeyDisplay,
    voiceActivityThreshold: voice.voiceActivityThreshold,
    echoCancellation: voice.echoCancellation,
    noiseSuppression: voice.noiseSuppression,
    autoGainControl: voice.autoGainControl,
    voiceIsolation: voice.voiceIsolation,
    micQuality: voice.micQuality,
    soundboardVolume: voice.soundboardVolume,
    entranceSoundsOn: voice.entranceSoundsOn,
    setInputMode: voice.setInputMode,
    setPushToTalkKey: voice.setPushToTalkKey,
    setVoiceActivityThreshold: voice.setVoiceActivityThreshold,
    setEchoCancellation: (enabled) => voice.setAudioProcessing('echoCancellation', enabled),
    setNoiseSuppression: (enabled) => voice.setAudioProcessing('noiseSuppression', enabled),
    setAutoGainControl: (enabled) => voice.setAudioProcessing('autoGainControl', enabled),
    setVoiceIsolation: (enabled) => voice.setAudioProcessing('voiceIsolation', enabled),
    setMicQuality: voice.setMicQuality,
    setSoundboardVolume: voice.setSoundboardVolume,
    setEntranceSoundsOn: voice.setEntranceSoundsOn,
  };
}
