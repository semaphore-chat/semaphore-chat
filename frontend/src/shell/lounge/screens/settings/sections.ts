/**
 * The user settings' sections (`/settings/:section`) and where Back leaves settings to. Eager and tiny: the screen
 * and its tests share it.
 */
import { USER_SETTINGS_PATH } from '../../../loungeRoutes';

export { USER_SETTINGS_PATH };

export type UserSettingsSectionId = 'profile' | 'clips' | 'notifications' | 'voice' | 'appearance' | 'privacy' | 'sessions' | 'app';

export interface UserSettingsSection {
  readonly id: UserSettingsSectionId;
  readonly name: string;
}

/**
 * In the nav's order, the old Settings page's, after Profile (first, as Discord's; #848 C4, U2). Privacy is left out on a server without the setting
 * (`usePrivacySettings().supported`), and Get the app where there is neither a native app nor a web install (`useAppSection`).
 */
export const USER_SETTINGS_SECTIONS: readonly UserSettingsSection[] = [
  { id: 'profile', name: 'Profile' },
  { id: 'clips', name: 'Clips' },
  { id: 'notifications', name: 'Notifications' },
  { id: 'voice', name: 'Voice & video' },
  { id: 'appearance', name: 'Appearance' },
  { id: 'privacy', name: 'Privacy' },
  { id: 'sessions', name: 'Sessions' },
  { id: 'app', name: 'Get the app' },
];


export function userSettingsPath(section: string): string {
  return `/settings/${section}`;
}

/**
 * The voice and video section's path. It is the new shell's now (U1b), as is this row; the stage's quick panel still
 * links here ("More voice settings"), which lands on this section.
 */
export const CLASSIC_VOICE_SETTINGS_PATH = '/settings/voice';

/** The sections listed. */
export function shownSections(privacy: boolean, app: boolean): UserSettingsSection[] {
  return USER_SETTINGS_SECTIONS.filter(
    (section) => (privacy || section.id !== 'privacy') && (app || section.id !== 'app'),
  );
}

/** The section a path names; an unknown (or hidden) one is the first. */
export function sectionFor(id: string | undefined, privacy: boolean, app = false): UserSettingsSection {
  const shown = shownSections(privacy, app);
  return shown.find((section) => section.id === id) ?? shown[0];
}

// Where Back leaves settings to lives in the eager shell (settingsReturn.ts): the session's sign-out clears it, and
// that path must not load a Lounge module with the new design off.
export { noteSettingsEntry, settingsReturnPath, forgetSettingsReturn } from '../../../settingsReturn';
