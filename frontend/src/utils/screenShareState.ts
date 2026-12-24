export interface ScreenShareSettings {
  resolution: string;
  fps: number;
  enableAudio: boolean;
}

/**
 * Default screen share settings. There is no picker of our own (the browser's
 * chooses the source), so this is what every screen share gets.
 */
export const DEFAULT_SCREEN_SHARE_SETTINGS: ScreenShareSettings = {
  resolution: '1080p',
  fps: 60,
  enableAudio: true,
};
