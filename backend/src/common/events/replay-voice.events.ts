/** A user changed "Keep my voice out of replays" (already saved). */
export const REPLAY_VOICE_SETTING_CHANGED = 'replayVoice.settingChanged';

export interface ReplayVoiceSettingChangedEvent {
  userId: string;
}
