/**
 * Instance administration (#848 C4): who may open which page, and the dashboard's data.
 *
 * The gates are the server's own RBAC checks (users, communities, invites, roles, storage and
 * settings controllers). The instance OWNER passes every check; otherwise the actions come from the user's
 * instance roles, read once for every page.
 *
 * Headless: no UI imports (see the `src/data` lint block in eslint.config.js).
 */
import { useMemo } from 'react';
import { useQuery, type UseQueryResult } from '@tanstack/react-query';
import {
  instanceControllerGetStatsOptions,
  livekitControllerValidateConfigurationOptions,
  storageQuotaControllerGetInstanceStorageStatsOptions,
} from '../api-client/@tanstack/react-query.gen';
import type {
  ErrorResponseDto,
  InstanceStatsResponseDto,
  InstanceStorageStatsDto,
  LivekitHealthResponseDto,
} from '../api-client/types.gen';
import { RBAC_ACTIONS } from '../constants/rbacActions';
import { useMyInstanceRoles } from '../features/roles/useUserPermissions';
import { useCurrentUser } from '../hooks/useCurrentUser';

/** Every page of the instance admin. */
export type InstanceAdminSectionId =
  | 'dashboard'
  | 'users'
  | 'communities'
  | 'invites'
  | 'roles'
  | 'storage'
  | 'settings'
  | 'signIn';

/** The actions the user holds: every action (the instance OWNER), or the union of their instance roles' actions. */
export type HeldActions = 'all' | ReadonlySet<string>;

/** Who is acting: the self rules (ban, delete, an owner's password) and the owner-only rules need it. */
export interface InstanceAdminActor {
  id: string;
  isOwner: boolean;
}

/** What the users page's actions need, as the backend gates them (`user.controller.ts`). */
export interface AdminUsersRights {
  /** `READ_USER`: the list. */
  read: boolean;
  /** `UPDATE_USER`: promote, demote and reset a password. */
  update: boolean;
  /** `BAN_USER`: ban and unban. */
  ban: boolean;
  /** `DELETE_USER`: delete an account. */
  remove: boolean;
  /**
   * `READ_INSTANCE_SETTINGS` (list roles) and `READ_USER` (the role's users) and `UPDATE_USER` (assign or remove):
   * the instance roles dialog.
   */
  roles: boolean;
  /** Only an owner may grant or take away the owner role (`user.service.ts:541`). */
  actorIsOwner: boolean;
  /** The actor's own account: no ban and no delete (`user.service.ts:596`, `:734`). */
  actorId: string | null;
}

/** What the communities page needs: `READ_ALL_COMMUNITIES`, and `DELETE_COMMUNITY` to force-delete one. */
export interface AdminCommunitiesRights {
  read: boolean;
  remove: boolean;
}

/** What the invites page needs: `READ_INSTANCE_INVITE`, `CREATE_INSTANCE_INVITE` and `DELETE_INSTANCE_INVITE`. */
export interface AdminInvitesRights {
  read: boolean;
  create: boolean;
  remove: boolean;
}

/** What the roles page needs: `READ_INSTANCE_SETTINGS` and `UPDATE_INSTANCE_SETTINGS`, plus the role's users. */
export interface AdminRolesRights {
  read: boolean;
  write: boolean;
  /** `READ_USER`: the users assigned to a role. */
  readUsers: boolean;
  /** `UPDATE_USER`: assign and remove roles. */
  assign: boolean;
  /** The actor's own account, whose removal needs the self warning. */
  actorId: string | null;
}

/** What the storage page needs: `MANAGE_USER_STORAGE`. */
export interface AdminStorageRights {
  read: boolean;
}

/** What the settings page needs: `READ_INSTANCE_SETTINGS` and `UPDATE_INSTANCE_SETTINGS`. */
export interface AdminSettingsRights {
  read: boolean;
  write: boolean;
}

/** The sign-in provider's settings are the instance owner's alone (`OwnerGuard`). */
export interface AdminSignInRights {
  read: boolean;
}

/** What the dashboard needs: `READ_INSTANCE_STATS` (the totals and the storage/server panel). */
export interface AdminDashboardRights {
  read: boolean;
}

export interface InstanceAdminRights {
  dashboard: AdminDashboardRights;
  users: AdminUsersRights;
  communities: AdminCommunitiesRights;
  invites: AdminInvitesRights;
  roles: AdminRolesRights;
  storage: AdminStorageRights;
  settings: AdminSettingsRights;
  signIn: AdminSignInRights;
}

export interface InstanceAdminAccess {
  /** The user's roles (and profile) have loaded: the gates below are known. */
  ready: boolean;
  /** Which page the user may open; the nav shows these, in the sections' order. */
  sections: Record<InstanceAdminSectionId, boolean>;
  rights: InstanceAdminRights;
}

const holds = (held: HeldActions, action: string): boolean => held === 'all' || held.has(action);
const holdsAll = (held: HeldActions, actions: readonly string[]): boolean => actions.every((action) => holds(held, action));

/**
 * Pure: the pages and their actions, by the gates the backend checks. `actor` adds who is acting; without it the
 * owner-only actions stay hidden (and no account counts as the actor's own), which is the safe answer.
 */
export function instanceAdminAccess(
  held: HeldActions,
  actor: InstanceAdminActor | null = null,
): Omit<InstanceAdminAccess, 'ready'> {
  const dashboard = holds(held, RBAC_ACTIONS.READ_INSTANCE_STATS);
  const usersRead = holds(held, RBAC_ACTIONS.READ_USER);
  const users = {
    read: usersRead,
    update: holds(held, RBAC_ACTIONS.UPDATE_USER),
    ban: holds(held, RBAC_ACTIONS.BAN_USER),
    remove: holds(held, RBAC_ACTIONS.DELETE_USER),
    roles: usersRead && holdsAll(held, [RBAC_ACTIONS.READ_INSTANCE_SETTINGS, RBAC_ACTIONS.UPDATE_USER]),
    actorIsOwner: actor?.isOwner ?? held === 'all',
    actorId: actor?.id ?? null,
  };
  const communities = {
    read: holds(held, RBAC_ACTIONS.READ_ALL_COMMUNITIES),
    remove: holds(held, RBAC_ACTIONS.DELETE_COMMUNITY),
  };
  const invites = {
    read: holds(held, RBAC_ACTIONS.READ_INSTANCE_INVITE),
    create: holds(held, RBAC_ACTIONS.CREATE_INSTANCE_INVITE),
    remove: holds(held, RBAC_ACTIONS.DELETE_INSTANCE_INVITE),
  };
  const roles = {
    read: holds(held, RBAC_ACTIONS.READ_INSTANCE_SETTINGS),
    write: holds(held, RBAC_ACTIONS.UPDATE_INSTANCE_SETTINGS),
    readUsers: usersRead,
    assign: holds(held, RBAC_ACTIONS.UPDATE_USER),
    actorId: actor?.id ?? null,
  };
  const storage = { read: holds(held, RBAC_ACTIONS.MANAGE_USER_STORAGE) };
  const settings = {
    read: holds(held, RBAC_ACTIONS.READ_INSTANCE_SETTINGS),
    write: holds(held, RBAC_ACTIONS.UPDATE_INSTANCE_SETTINGS),
  };
  const signIn = { read: users.actorIsOwner };
  return {
    sections: {
      dashboard,
      users: users.read,
      communities: communities.read,
      invites: invites.read,
      roles: roles.read,
      storage: storage.read,
      settings: settings.read,
      signIn: signIn.read,
    },
    rights: { dashboard: { read: dashboard }, users, communities, invites, roles, storage, settings, signIn },
  };
}

/** Pure: the user may open at least one page. */
export function hasInstanceAdmin(access: Pick<InstanceAdminAccess, 'sections'>): boolean {
  return Object.values(access.sections).some(Boolean);
}

const NONE: ReadonlySet<string> = new Set();

const heldBy = (roles: { roles: { actions: readonly string[] }[] } | undefined): ReadonlySet<string> =>
  roles ? new Set(roles.roles.flatMap((role) => role.actions)) : NONE;

/** The pages and actions the signed-in user may use, from their instance roles (the OWNER may use all). */
export function useInstanceAdminAccess(): InstanceAdminAccess {
  const { user, isLoading: userLoading } = useCurrentUser();
  const instance = useMyInstanceRoles();
  const owner = user?.role === 'OWNER';
  const ready = owner || (!(userLoading && !user) && !instance.isPending);
  const roles = instance.data;
  const actorId = user?.id ?? '';
  return useMemo(() => {
    const access = instanceAdminAccess(owner ? 'all' : heldBy(roles), { id: actorId, isOwner: owner });
    return { ...access, ready };
  }, [owner, roles, ready, actorId]);
}

/** The dashboard's three loads: the instance's totals, its storage and server, and whether LiveKit is configured. */
export interface InstanceDashboard {
  stats: InstanceStatsResponseDto | undefined;
  statsQuery: UseQueryResult<InstanceStatsResponseDto, ErrorResponseDto>;
  storage: InstanceStorageStatsDto | undefined;
  storageQuery: UseQueryResult<InstanceStorageStatsDto, ErrorResponseDto>;
  livekit: LivekitHealthResponseDto | undefined;
}

export function useInstanceDashboard(enabled: boolean): InstanceDashboard {
  const statsQuery = useQuery({ ...instanceControllerGetStatsOptions(), enabled });
  const storageQuery = useQuery({ ...storageQuotaControllerGetInstanceStorageStatsOptions(), enabled });
  const livekitQuery = useQuery({ ...livekitControllerValidateConfigurationOptions(), enabled });
  return {
    stats: statsQuery.data,
    statsQuery,
    storage: storageQuery.data,
    storageQuery,
    livekit: livekitQuery.data,
  };
}

/** "3d 4h", "4h 12m", "12m": how long the server has been up. */
export function formatUptime(seconds: number): string {
  const days = Math.floor(seconds / 86400);
  const hours = Math.floor((seconds % 86400) / 3600);
  const minutes = Math.floor((seconds % 3600) / 60);
  if (days > 0) return `${days}d ${hours}h`;
  if (hours > 0) return `${hours}h ${minutes}m`;
  return `${minutes}m`;
}

const COMPACT_FROM = 1_000_000;
const compactFormat = new Intl.NumberFormat(undefined, { notation: 'compact', maximumFractionDigits: 1 });

/** A count, from a million up compact ("1.2M") so two tiles still fit side by side on a phone. */
export function formatCount(value: number): string {
  return value >= COMPACT_FROM ? compactFormat.format(value) : value.toLocaleString();
}

/** Each storage resource type (`ResourceType`) in words, the native dashboard's labels (`storage_kind_label`). */
const STORAGE_KIND_LABELS: Record<string, string> = {
  USER_AVATAR: 'Profile pictures',
  USER_BANNER: 'Profile banners',
  COMMUNITY_AVATAR: 'Community icons',
  COMMUNITY_BANNER: 'Community banners',
  MESSAGE_ATTACHMENT: 'Message attachments',
  CUSTOM_EMOJI: 'Custom emoji',
  REPLAY_CLIP: 'Replay clips',
  SOUNDBOARD_SOUND: 'Soundboard sounds',
};

/** A storage resource type as a user reads it; an unknown wire name still reads as words, capitalized. */
export function storageKindLabel(kind: string): string {
  const known = STORAGE_KIND_LABELS[kind];
  if (typeof known === 'string') return known;
  const label = kind.replace(/_/g, ' ').toLowerCase();
  return label.charAt(0).toUpperCase() + label.slice(1);
}
