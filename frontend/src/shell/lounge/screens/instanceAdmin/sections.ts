/**
 * Instance administration's pages (#848 C4), in the nav's order: the dashboard, then the instance's people, places,
 * invites, roles, storage and its settings.
 */
import type { InstanceAdminAccess, InstanceAdminSectionId } from '../../../../data/instanceAdmin';
export type { InstanceAdminSectionId } from '../../../../data/instanceAdmin';
import {
  INSTANCE_ADMIN_COMMUNITIES_PATH,
  INSTANCE_ADMIN_INVITES_PATH,
  INSTANCE_ADMIN_PATH,
  INSTANCE_ADMIN_ROLES_PATH,
  INSTANCE_ADMIN_SETTINGS_PATH,
  INSTANCE_ADMIN_SIGN_IN_PATH,
  INSTANCE_ADMIN_STORAGE_PATH,
  INSTANCE_ADMIN_USERS_PATH,
} from '../../../loungeRoutes';

export interface InstanceAdminSection {
  readonly id: InstanceAdminSectionId;
  readonly name: string;
  readonly path: string;
}

export const INSTANCE_ADMIN_SECTIONS: readonly InstanceAdminSection[] = [
  { id: 'dashboard', name: 'Dashboard', path: INSTANCE_ADMIN_PATH },
  { id: 'users', name: 'Users', path: INSTANCE_ADMIN_USERS_PATH },
  { id: 'communities', name: 'Communities', path: INSTANCE_ADMIN_COMMUNITIES_PATH },
  { id: 'invites', name: 'Invites', path: INSTANCE_ADMIN_INVITES_PATH },
  { id: 'roles', name: 'Roles', path: INSTANCE_ADMIN_ROLES_PATH },
  { id: 'storage', name: 'Storage', path: INSTANCE_ADMIN_STORAGE_PATH },
  { id: 'settings', name: 'Settings', path: INSTANCE_ADMIN_SETTINGS_PATH },
  { id: 'signIn', name: 'Sign-in', path: INSTANCE_ADMIN_SIGN_IN_PATH },
];

/** Pure: the pages the user may open, in the nav's order. */
export function visibleSections(access: Pick<InstanceAdminAccess, 'sections'>): InstanceAdminSection[] {
  return INSTANCE_ADMIN_SECTIONS.filter((section) => access.sections[section.id]);
}

/** Pure: the page's name and path, by id. */
export function sectionById(id: InstanceAdminSectionId): InstanceAdminSection {
  return INSTANCE_ADMIN_SECTIONS.find((section) => section.id === id) ?? INSTANCE_ADMIN_SECTIONS[0];
}
