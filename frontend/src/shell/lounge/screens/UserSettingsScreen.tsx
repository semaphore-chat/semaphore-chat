/**
 * The user's settings (`/settings` and `/settings/:section`) on the `settings` template (#848 C4, U1a): Notifications,
 * Appearance, Privacy and Sessions, on the data hooks the old Settings page shares (`src/data/notificationSettings`,
 * `privacySettings`, `sessions`; appearance through the app's ThemeProvider, `useAppearanceSettings`).
 *
 * The list path shows the list on a phone and the first section beside it at compact and wide; a section's path shows
 * that section, with Back to the list on a phone. Back in the nav (and Escape at compact and wide) leaves settings to
 * where they were opened from, as Discord's settings close.
 */
import { useEffect, lazy, Suspense, startTransition, type JSX } from 'react';
import { useNavigate } from 'react-router-dom';
import { Icon, ListRow, Stack, useScreenEscape, useWidthRange, ESCAPE_PRIORITY } from '../../../kit';
import { usePrivacySettings } from '../../../data/privacySettings';
import { useSettingsChrome, type LoungeParams, type LoungeScreenProps, type SettingsScreen } from '../screen';
import { ProfileSection } from './settings/ProfileSection';
import { NotificationsSection } from './settings/NotificationsSection';
import { VoiceVideoSection } from './settings/VoiceVideoSection';
import { AppearanceSection } from './settings/AppearanceSection';
import { PrivacySection } from './settings/PrivacySection';
import { SessionsSection } from './settings/SessionsSection';
import { AppSection } from './settings/AppSection';
import { SectionSkeleton } from './settings/parts';
import { useAppSection } from './settings/useAppSection';
import {
  USER_SETTINGS_PATH,
  forgetSettingsReturn,
  noteSettingsEntry,
  sectionFor,
  shownSections,
  settingsReturnPath,
  userSettingsPath,
} from './settings/sections';

const ClipsSection = lazy(() => import('./settings/ClipsSection').then((m) => ({ default: m.ClipsSection })));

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
  const app = useAppSection().shown;
  const current = sectionFor(params.section, privacy, app);
  // The list path names no section: a phone shows only the list, so nothing is chosen.
  const chosen = params.section !== undefined || !phone;
  return (
    <Stack gap="xs">
      <ListRow primary="Back" leading={<Icon name="ArrowLeft" size="md" />} onClick={leave} />
      {shownSections(privacy, app).map((section) => (
        <ListRow
          key={section.id}
          primary={section.name}
          selected={chosen && section.id === current.id}
          chevron={phone}
          onClick={() => go(userSettingsPath(section.id))}
        />
      ))}
    </Stack>
  );
}

function UserSettingsContent({ params }: LoungeScreenProps): JSX.Element {
  const { supported: privacy } = usePrivacySettings();
  const app = useAppSection().shown;
  const section = sectionFor(params.section, privacy, app);
  switch (section.id) {
    case 'profile':
      return <ProfileSection />;
    case 'clips':
      return (
        <Suspense fallback={<SectionSkeleton title="Clips" label="Loading clips" />}>
          <ClipsSection />
        </Suspense>
      );
    case 'notifications':
      return <NotificationsSection />;
    case 'voice':
      return <VoiceVideoSection />;
    case 'appearance':
      return <AppearanceSection />;
    case 'privacy':
      return <PrivacySection />;
    case 'sessions':
      return <SessionsSection />;
    case 'app':
      return <AppSection />;
  }
}

/**
 * "Settings" (the nav island's title at compact and wide); on a phone, a section's path is named after the section
 * (the header beside Back).
 */
function useUserSettingsTitle(params: LoungeParams): string {
  const { supported: privacy } = usePrivacySettings();
  const phone = useWidthRange() === 'phone';
  const app = useAppSection().shown;
  return params.section === undefined || !phone ? 'Settings' : sectionFor(params.section, privacy, app).name;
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
