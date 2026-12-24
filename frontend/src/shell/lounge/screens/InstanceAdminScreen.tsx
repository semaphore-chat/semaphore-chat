/**
 * Instance administration (`/admin` and each page, #848 C4) on the `settings` template: the pages in the nav island
 * with "Back to the app", and the chosen page in the content island. A page shows only to someone whose instance roles
 * include the permission the server checks for it; a phone shows the list first, as user settings do.
 *
 * Each route loads the descriptor for its own page, so a page never has to read the URL to know which one it is (a
 * story or a native shell can render it the same way).
 */
import type { JSX } from 'react';
import { useNavigate } from 'react-router-dom';
import { Icon, ListRow, Stack, useScreenEscape, useWidthRange, ESCAPE_PRIORITY } from '../../../kit';
import { useInstanceAdminAccess } from '../../../data/instanceAdmin';
import { INSTANCE_ADMIN_PATH } from '../../loungeRoutes';
import { useSettingsChrome, type LoungeParams, type SettingsScreen } from '../screen';
import { SectionSkeleton } from './settings/parts';
import { DashboardSection } from './instanceAdmin/DashboardSection';
import { UsersSection } from './instanceAdmin/UsersSection';
import { CommunitiesSection } from './instanceAdmin/CommunitiesSection';
import { InvitesSection } from './instanceAdmin/InvitesSection';
import { RolesSection } from './instanceAdmin/RolesSection';
import { StorageSection } from './instanceAdmin/StorageSection';
import { SettingsSection } from './instanceAdmin/SettingsSection';
import { sectionById, visibleSections, type InstanceAdminSectionId } from './instanceAdmin/sections';

const ADMIN_DEBUG_PATH = '/admin/debug';

/** Leaves the admin pages for the app, unless an unsaved section footer holds the page. */
function useLeave(): () => void {
  const navigate = useNavigate();
  const { hasFooter, flagFooter } = useSettingsChrome();
  return () => {
    if (hasFooter) {
      flagFooter();
      return;
    }
    void navigate('/');
  };
}

function InstanceAdminNav({ current }: { current: InstanceAdminSectionId }): JSX.Element {
  const navigate = useNavigate();
  const access = useInstanceAdminAccess();
  const phone = useWidthRange() === 'phone';
  const leave = useLeave();
  useScreenEscape(() => {
    if (phone) return false;
    leave();
    return true;
  }, ESCAPE_PRIORITY.conversation);

  return (
    <Stack gap="xs">
      <ListRow primary="Back to the app" leading={<Icon name="ArrowLeft" size="md" />} onClick={leave} />
      {access.ready &&
        visibleSections(access).map((section) => (
          <ListRow
            key={section.id}
            primary={section.name}
            selected={section.id === current}
            chevron={phone}
            onClick={() => void navigate(section.path)}
          />
        ))}
      {/* Has no new screen: the old design shows it. */}
      {access.ready && visibleSections(access).length > 0 && (
        <ListRow primary="Debug" chevron={phone} onClick={() => void navigate(ADMIN_DEBUG_PATH)} />
      )}
    </Stack>
  );
}

function InstanceAdminContent({ section }: { section: InstanceAdminSectionId }): JSX.Element {
  const navigate = useNavigate();
  const access = useInstanceAdminAccess();
  if (!access.ready) return <SectionSkeleton title="Instance admin" label="Loading instance administration" />;
  const back = () => void navigate(INSTANCE_ADMIN_PATH);
  switch (section) {
    case 'users':
      return <UsersSection rights={access.rights.users} onBack={back} />;
    case 'communities':
      return <CommunitiesSection rights={access.rights.communities} onBack={back} />;
    case 'invites':
      return <InvitesSection rights={access.rights.invites} onBack={back} />;
    case 'roles':
      return <RolesSection rights={access.rights.roles} onBack={back} />;
    case 'storage':
      return <StorageSection rights={access.rights.storage} onBack={back} />;
    case 'settings':
      return <SettingsSection rights={access.rights.settings} onBack={back} />;
    default:
      return <DashboardSection rights={access.rights.dashboard} sections={access.sections} onBack={back} />;
  }
}

/** The pages made of a wide table: they take the island's whole width. */
const TABLE_PAGES: ReadonlySet<InstanceAdminSectionId> = new Set<InstanceAdminSectionId>(['users', 'communities', 'invites', 'storage']);

/** A descriptor for one page: its nav, its content and its title (a phone names the page beside Back). */
function makeInstanceAdminScreen(section: InstanceAdminSectionId, phonePane: 'nav' | 'content'): SettingsScreen {
  function Nav(): JSX.Element {
    return <InstanceAdminNav current={section} />;
  }
  function Content(): JSX.Element {
    return <InstanceAdminContent section={section} />;
  }
  function useTitle(_params: LoungeParams): string {
    const phone = useWidthRange() === 'phone';
    return phone && section !== 'dashboard' ? sectionById(section).name : 'Instance admin';
  }
  return {
    template: 'settings',
    place: 'none',
    phonePane,
    contentWidth: TABLE_PAGES.has(section) ? 'full' : undefined,
    Nav,
    navLabel: 'Instance admin sections',
    Content,
    phoneBackTo: () => INSTANCE_ADMIN_PATH,
    useTitle,
  };
}

/** `/admin`: the list (a phone) and the dashboard beside it. */
export const instanceAdminScreen: SettingsScreen = makeInstanceAdminScreen('dashboard', 'nav');

/** `/admin/users` and the rest: a phone shows the page, with Back to the list. */
export const instanceAdminUsersScreen: SettingsScreen = makeInstanceAdminScreen('users', 'content');
export const instanceAdminCommunitiesScreen: SettingsScreen = makeInstanceAdminScreen('communities', 'content');
export const instanceAdminInvitesScreen: SettingsScreen = makeInstanceAdminScreen('invites', 'content');
export const instanceAdminRolesScreen: SettingsScreen = makeInstanceAdminScreen('roles', 'content');
export const instanceAdminStorageScreen: SettingsScreen = makeInstanceAdminScreen('storage', 'content');
export const instanceAdminSettingsScreen: SettingsScreen = makeInstanceAdminScreen('settings', 'content');

export default instanceAdminScreen;
