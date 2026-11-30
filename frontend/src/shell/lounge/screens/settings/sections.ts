/**
 * The user settings' sections (`/settings/:section`) and where Back leaves settings to. Eager and tiny: the screen
 * and its tests share it.
 */
import { USER_SETTINGS_PATH } from '../../../loungeRoutes';

export { USER_SETTINGS_PATH };

export type UserSettingsSectionId = 'notifications' | 'appearance' | 'privacy' | 'sessions';

export interface UserSettingsSection {
  readonly id: UserSettingsSectionId;
  readonly name: string;
}

/** In the nav's order. Privacy is left out on a server without the setting (`usePrivacySettings().supported`). */
export const USER_SETTINGS_SECTIONS: readonly UserSettingsSection[] = [
  { id: 'notifications', name: 'Notifications' },
  { id: 'appearance', name: 'Appearance' },
  { id: 'privacy', name: 'Privacy' },
  { id: 'sessions', name: 'Sessions' },
];


export function userSettingsPath(section: string): string {
  return `/settings/${section}`;
}

/**
 * The old shell's voice and video settings, until the new shell has its own (U1b): `/settings/voice` is not a Lounge
 * route (`CLASSIC_STATIC_PATHS`), so it opens the old Settings page on that section.
 */
export const CLASSIC_VOICE_SETTINGS_PATH = '/settings/voice';

/** The section a path names; an unknown (or hidden) one is the first. */
export function sectionFor(id: string | undefined, privacy: boolean): UserSettingsSection {
  const shown = USER_SETTINGS_SECTIONS.filter((section) => privacy || section.id !== 'privacy');
  return shown.find((section) => section.id === id) ?? shown[0];
}

// Where Back leaves settings to lives in the eager shell (settingsReturn.ts): the session's sign-out clears it, and
// that path must not load a Lounge module with the new design off.
export { noteSettingsEntry, settingsReturnPath, forgetSettingsReturn } from '../../../settingsReturn';
