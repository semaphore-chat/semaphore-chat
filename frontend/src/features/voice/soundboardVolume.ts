/**
 * The overall "Soundboard volume" (0 to 100, this device), as the voice settings store it. No React and no
 * livekit-client: the players and the always-mounted audio paths read it. 0 means off: nothing is fetched.
 */
import { getCachedItem } from '../../utils/storage';

export const VOICE_SETTINGS_STORAGE_KEY = 'semaphore_voice_settings';
export const VOICE_SETTINGS_CHANGED_EVENT = 'semaphore:voice-settings-changed';
const DEVICE_PREFERENCES_KEY = 'semaphore_device_preferences';
export const DEFAULT_SOUNDBOARD_VOLUME = 100;

/** A stored or hand-edited value: missing or invalid reads as 100. */
export function toSoundboardVolume(value: unknown): number {
  if (typeof value !== 'number' || !Number.isFinite(value) || value < 0 || value > 100) {
    return DEFAULT_SOUNDBOARD_VOLUME;
  }
  return Math.round(value);
}

export function getSoundboardVolume(): number {
  return toSoundboardVolume(
    getCachedItem<{ soundboardVolume?: unknown }>(VOICE_SETTINGS_STORAGE_KEY)?.soundboardVolume,
  );
}

/** "Play entrance sounds" (this device): on unless it was switched off. */
export function getEntranceSoundsOn(): boolean {
  return getCachedItem<{ entranceSoundsOn?: unknown }>(VOICE_SETTINGS_STORAGE_KEY)?.entranceSoundsOn !== false;
}

/** The chosen speaker: the call's selection, else the stored device preference. */
export function chosenOutputId(selected: string | null | undefined): string | undefined {
  return selected ?? getCachedItem<{ audioOutputDeviceId?: string }>(DEVICE_PREFERENCES_KEY)?.audioOutputDeviceId;
}

/** Calls `listener` when the voice settings are saved in this tab or another. Returns the unsubscribe. */
export function subscribeSoundboardVolume(listener: () => void): () => void {
  window.addEventListener(VOICE_SETTINGS_CHANGED_EVENT, listener);
  window.addEventListener('storage', listener);
  return () => {
    window.removeEventListener(VOICE_SETTINGS_CHANGED_EVENT, listener);
    window.removeEventListener('storage', listener);
  };
}
