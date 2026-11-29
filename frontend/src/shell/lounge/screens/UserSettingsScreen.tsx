/**
 * The user's settings (`/settings` and `/settings/:section`) on the `settings` template (#848 C4, U1a): Notifications,
 * Appearance, Privacy and Sessions, on the data hooks the old Settings page shares (`src/data/notificationSettings`,
 * `privacySettings`, `sessions`; appearance through the app's ThemeProvider, `useAppearanceSettings`).
 *
 * The list path shows the list on a phone and the first section beside it at compact and wide; a section's path shows
 * that section, with Back to the list on a phone. Back in the nav (and Escape at compact and wide) leaves settings to
 * where they were opened from, as Discord's settings close. "Voice & video" opens the old shell's section
 * (`/settings/voice`) until the new shell has its own (U1b).
 */
import { useEffect, startTransition, type JSX } from 'react';
import { useNavigate } from 'react-router-dom';
import { Icon, ListRow, Stack, useScreenEscape, useWidthRange, ESCAPE_PRIORITY } from '../../../kit';
import { usePrivacySettings } from '../../../data/privacySettings';
import { useSettingsChrome, type LoungeParams, type LoungeScreenProps, type SettingsScreen } from '../screen';
import { NotificationsSection } from './settings/NotificationsSection';
import { AppearanceSection } from './settings/AppearanceSection';
import { PrivacySection } from './settings/PrivacySection';
import { SessionsSection } from './settings/SessionsSection';
import {
  CLASSIC_VOICE_SETTINGS_PATH,
  USER_SETTINGS_PATH,
  USER_SETTINGS_SECTIONS,
  forgetSettingsReturn,
  noteSettingsEntry,
  sectionFor,
  settingsReturnPath,
  userSettingsPath,
} from './settings/sections';

/**
 * Leaves settings to where they were opened from. With unsaved changes in a section's footer it stays and flags the
 * footer instead, as Discord's settings do.
 */
function useLeaveSettings(): () => void {
  const navigate = useNavigate();
  const { hasFooter, flagFooter } = useSettingsChrome();
  return () => {
    if (hasFooter) {
      flagFooter();
      return;
    }
    const to = settingsReturnPath();
    forgetSettingsReturn();
    startTransition(() => void navigate(to));
  };
}

function UserSettingsNav({ params }: LoungeScreenProps): JSX.Element {
  const navigate = useNavigate();
  const { hasFooter, flagFooter } = useSettingsChrome();
  const leave = useLeaveSettings();
  /** Goes to a settings path, unless unsaved changes hold the section. */
  const go = (to: string) => {
    if (hasFooter) flagFooter();
    else startTransition(() => void navigate(to));
  };
  const { supported: privacy } = usePrivacySettings();
  const phone = useWidthRange() === 'phone';
  // After the frame noted this path (its layout effect), so the path before it is where settings were opened from.
  useEffect(() => noteSettingsEntry(), []);
  useScreenEscape(() => {
    if (phone) return false;
    leave();
    return true;
  }, ESCAPE_PRIORITY.conversation);
  const current = sectionFor(params.section, privacy);
  // The list path names no section: a phone shows only the list, so nothing is chosen.
  const chosen = params.section !== undefined || !phone;
  return (
    <Stack gap="xs">
      <ListRow primary="Back" leading={<Icon name="ArrowLeft" size="md" />} onClick={leave} />
      {USER_SETTINGS_SECTIONS.filter((section) => privacy || section.id !== 'privacy').map((section) => (
        <ListRow
          key={section.id}
          primary={section.name}
          selected={chosen && section.id === current.id}
          chevron={phone}
          onClick={() => go(userSettingsPath(section.id))}
        />
      ))}
      <ListRow
        primary="Voice & video"
        secondary="Opens the classic settings for now"
        trailing={<Icon name="ExternalLink" size="sm" tone="secondary" />}
        onClick={() => go(CLASSIC_VOICE_SETTINGS_PATH)}
      />
    </Stack>
  );
}

function UserSettingsContent({ params }: LoungeScreenProps): JSX.Element {
  const { supported: privacy } = usePrivacySettings();
  const section = sectionFor(params.section, privacy);
  switch (section.id) {
    case 'notifications':
      return <NotificationsSection />;
    case 'appearance':
      return <AppearanceSection />;
    case 'privacy':
      return <PrivacySection />;
    case 'sessions':
      return <SessionsSection />;
  }
}

/**
 * "Settings" (the nav island's title at compact and wide); on a phone, a section's path is named after the section
 * (the header beside Back).
 */
function useUserSettingsTitle(params: LoungeParams): string {
  const { supported: privacy } = usePrivacySettings();
  const phone = useWidthRange() === 'phone';
  return params.section === undefined || !phone ? 'Settings' : sectionFor(params.section, privacy).name;
}

/** The list path's screen: a phone shows the list. */
export const userSettingsListScreen: SettingsScreen = {
  template: 'settings',
  place: 'none',
  phonePane: 'nav',
  Nav: UserSettingsNav,
  navLabel: 'Settings sections',
  Content: UserSettingsContent,
  phoneBackTo: () => USER_SETTINGS_PATH,
  useTitle: useUserSettingsTitle,
};

/** A section's screen: a phone shows the section, with Back to the list. */
export const userSettingsSectionScreen: SettingsScreen = { ...userSettingsListScreen, phonePane: 'content' };

/** Used by the list path's route: the section path's route loads the same module (`userSettingsSectionScreen`). */
export default userSettingsListScreen;
