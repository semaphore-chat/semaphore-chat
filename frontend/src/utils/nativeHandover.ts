/**
 * Reads what the native desktop app takes over from this one: the server in
 * use, the volumes set per person and the voice settings. Only these keys are
 * read, never the sign-in.
 */
import { SCREENSHARE_VOLUME_STORAGE_PREFIX, VOLUME_STORAGE_PREFIX } from '../constants/voice';
import { getStoredVolumePercent } from '../features/voice/volumeStorage';
import { TRACK_SOURCE } from '../features/voice/livekitEvents';
import { VOICE_SETTINGS_KEY, type VoiceSettings } from '../hooks/useVoiceSettings';
import type { NativeHandover } from '../types/electron-api';
import { getActiveServer } from './serverStorage';
import { getCachedItem } from './storage';

/** The stored volumes under one prefix that aren't the 100% default. */
function storedVolumes(prefix: string, source: string): Record<string, number> {
  const volumes: Record<string, number> = {};
  for (const key of Object.keys(localStorage)) {
    if (!key.startsWith(prefix)) continue;
    const userId = key.slice(prefix.length);
    // `<id>:last` is the value an unmute restores, not a volume in use.
    if (userId.includes(':')) continue;
    const percent = getStoredVolumePercent(userId, source);
    if (percent !== null && percent !== 100) volumes[userId] = percent;
  }
  return volumes;
}

/**
 * The name to hand over. A server saved with the name left blank is stored under
 * its hostname (see ConnectionWizard), which native must not take as chosen.
 */
function chosenName(url: string, name: string): string | undefined {
  try {
    if (name.trim().toLowerCase() === new URL(url).hostname.toLowerCase()) return undefined;
  } catch {
    // Not a URL: nothing to compare with.
  }
  return name;
}

export function collectNativeHandover(): NativeHandover {
  const handover: NativeHandover = {};
  try {
    const active = getActiveServer();
    if (active) handover.server = { url: active.url, name: chosenName(active.url, active.name) };
    handover.userVolumes = storedVolumes(VOLUME_STORAGE_PREFIX, TRACK_SOURCE.Microphone);
    handover.screenShareVolumes = storedVolumes(
      SCREENSHARE_VOLUME_STORAGE_PREFIX,
      TRACK_SOURCE.ScreenShareAudio,
    );
  } catch {
    // Storage unavailable or unreadable: hand over what was read.
  }
  // Only settings the person has saved: native has its own defaults.
  const voice = getCachedItem<Partial<VoiceSettings>>(VOICE_SETTINGS_KEY);
  if (voice) {
    handover.voice = {
      echoCancellation: voice.echoCancellation,
      noiseSuppression: voice.noiseSuppression,
      autoGainControl: voice.autoGainControl,
      inputMode: voice.inputMode,
      voiceActivityThreshold: voice.voiceActivityThreshold,
      pushToTalkKey: voice.pushToTalkKey,
      micQuality: voice.micQuality,
    };
  }
  return handover;
}
