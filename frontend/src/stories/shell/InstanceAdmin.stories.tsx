/**
 * Instance administration in the Lounge (#848 C4): the Dashboard, Users, Communities, Invites, Roles, Storage and
 * Settings pages on the real `settings` template, with their loading, empty, error, long and many states, the dialogs,
 * a page without its permission and a phone's list. Real handlers through the generated client, as the shell stories do.
 */
import { useRef, type JSX } from 'react';
import { delay, http, HttpResponse, type HttpHandler } from 'msw';
import { IncomingCallProvider } from '../../contexts/IncomingCallContext';
import {
  INSTANCE_ADMIN_COMMUNITIES_PATH,
  INSTANCE_ADMIN_INVITES_PATH,
  INSTANCE_ADMIN_PATH,
  INSTANCE_ADMIN_ROLES_PATH,
  INSTANCE_ADMIN_SETTINGS_PATH,
  INSTANCE_ADMIN_SIGN_IN_PATH,
  INSTANCE_ADMIN_STORAGE_PATH,
  INSTANCE_ADMIN_USERS_PATH,
  LOUNGE_ROUTES,
} from '../../shell/loungeRoutes';
import { LoungeFrame } from '../../shell/lounge/frame/LoungeFrame';
import type { ModeName } from '../../theme/derive/derivePalette';
import { defineComponent } from '../fixtures/componentStory';
import { KitFrameStage } from '../fixtures/kitStory';
import { buildScenario } from '../fixtures/builder';
import { bigCommunityScenario } from '../fixtures/scenarios';
import { useDriver, wait, type DriverStep } from '../fixtures/edge/chat';
import { oidcSettings } from '../fixtures/oidcSettings';
import type {
  AdminUserEntity,
  CommunityStatsDto,
  InstanceSettingsResponseDto,
  InstanceStorageStatsDto,
  InviteResponseDto,
  OidcSettingsResponseDto,
  RoleDto,
  UserStorageStatsDto,
} from '../../api-client/types.gen';

const AT = '2026-01-01T00:00:00.000Z';
const GB = 1024 ** 3;
const MB = 1024 ** 2;
const PRIMARY_COMMUNITY = bigCommunityScenario.communities[0].id;

/** A signed-in plain user (not an instance owner, no instance role): every page is out of reach. */
const plainMemberScenario = buildScenario({ seed: 'instance-admin-plain', meOverrides: { role: 'USER' } });

const routeFor = (path: string) => {
  const route = LOUNGE_ROUTES.find((entry) => entry.path === path);
  if (!route) throw new Error(`No Lounge route for ${path}`);
  return route;
};

const pathFor = {
  dashboard: INSTANCE_ADMIN_PATH,
  users: INSTANCE_ADMIN_USERS_PATH,
  communities: INSTANCE_ADMIN_COMMUNITIES_PATH,
  invites: INSTANCE_ADMIN_INVITES_PATH,
  roles: INSTANCE_ADMIN_ROLES_PATH,
  storage: INSTANCE_ADMIN_STORAGE_PATH,
  settings: INSTANCE_ADMIN_SETTINGS_PATH,
  signIn: INSTANCE_ADMIN_SIGN_IN_PATH,
} as const;

const adminUser = (overrides: Partial<AdminUserEntity> = {}): AdminUserEntity => ({
  id: 'u-ada',
  username: 'ada',
  displayName: 'Ada Lovelace',
  email: null,
  verified: true,
  createdAt: AT,
  avatarUrl: null,
  bannerUrl: null,
  lastSeen: AT,
  bio: null,
  status: null,
  statusUpdatedAt: null,
  banned: false,
  bannedAt: null,
  bannedById: null,
  storageQuotaBytes: 5 * GB,
  storageUsedBytes: 1 * GB,
  hasPassword: true,
  linked: false,
  role: 'USER',
  ...overrides,
});

const USERS: AdminUserEntity[] = [
  adminUser({ id: 'me', username: 'alexk', displayName: 'Alex Kim', role: 'OWNER', lastSeen: null }),
  adminUser({ id: 'u-ada', username: 'ada', displayName: 'Ada Lovelace' }),
  adminUser({ id: 'u-grace', username: 'grace', displayName: 'Grace Hopper' }),
  adminUser({ id: 'u-banned', username: 'troll', displayName: null, banned: true, bannedAt: AT, bannedById: 'me' }),
  adminUser({ id: 'u-samira', username: 'samira', displayName: 'Samira' }),
  adminUser({ id: 'u-deleted', username: 'ghost', displayName: 'Ghost', lastSeen: null }),
];

const LONG_USERS: AdminUserEntity[] = [
  adminUser({
    id: 'u-long',
    username: 'maximilian_the_extraordinarily_long_username',
    displayName: 'Maximilian Alexander von Extraordinarily-Long',
  }),
  ...Array.from({ length: 12 }, (_, index) =>
    adminUser({
      id: `u-${index}`,
      username: `person-${index + 1}`,
      displayName: index % 3 === 0 ? `Person Number ${index + 1} With A Rather Long Display Name` : `Person ${index + 1}`,
      banned: index % 7 === 0,
    }),
  ),
];

const community = (overrides: Partial<CommunityStatsDto> = {}): CommunityStatsDto => ({
  id: 'c-1',
  name: 'Couch Co-op',
  description: 'Weeknight co-op, clips and the occasional speedrun.',
  avatar: null,
  banner: null,
  createdAt: AT,
  memberCount: 12,
  channelCount: 4,
  ...overrides,
});

const COMMUNITIES: CommunityStatsDto[] = [
  community(),
  community({ id: 'c-2', name: 'Book Club', description: 'One chapter a week.', memberCount: 34, channelCount: 3 }),
  community({ id: 'c-3', name: 'Speedrunners', description: null, memberCount: 3, channelCount: 1 }),
  community({ id: 'c-4', name: 'Music', description: 'Sharing what we listen to.', memberCount: 88, channelCount: 6 }),
];

const LONG_COMMUNITIES: CommunityStatsDto[] = [
  community({
    id: 'c-long',
    name: 'The Extremely Long-Named Saturday Morning Cartoon Appreciation Society and Snack Bar',
    description: 'Every Saturday we watch, argue and rank. '.repeat(4).trim(),
    memberCount: 123_456,
    channelCount: 42,
  }),
  ...Array.from({ length: 10 }, (_, index) =>
    community({
      id: `c-${index}`,
      name: `Community ${index + 1}`,
      description: index % 2 === 0 ? 'A community with people in it.' : null,
    }),
  ),
];

const invite = (overrides: Partial<InviteResponseDto> = {}): InviteResponseDto => ({
  id: 'i-abc123',
  code: 'abc123',
  createdById: 'me',
  maxUses: 10,
  uses: 2,
  validUntil: null,
  createdAt: AT,
  disabled: false,
  createdBy: { id: 'me', username: 'alexk', displayName: 'Alex Kim' },
  defaultCommunities: [{ id: 'd-1', communityId: PRIMARY_COMMUNITY }],
  usages: [],
  ...overrides,
});

const INVITES: InviteResponseDto[] = [
  invite(),
  invite({ id: 'i-old999', code: 'old999', uses: 1, maxUses: 1, validUntil: '2026-01-01T00:00:00.000Z' }),
  invite({ id: 'i-off', code: 'turnedOff', disabled: true }),
  invite({ id: 'i-never', code: 'neverExpires', maxUses: null, uses: 14 }),
];

const LONG_INVITES: InviteResponseDto[] = [
  invite({ id: 'i-long', code: 'the_invite_code_that_keeps_going_and_going_1234567890', maxUses: 1000, uses: 999 }),
  ...Array.from({ length: 10 }, (_, index) => invite({ id: `i-${index}`, code: `code${index + 1}`, uses: index })),
];

const role = (overrides: Partial<RoleDto> = {}): RoleDto => ({
  id: 'r-mod',
  name: 'Moderator',
  position: 1,
  colour: null,
  hoist: false,
  isDefault: false,
  createdAt: AT,
  actions: ['READ_USER', 'BAN_USER', 'DELETE_USER'],
  ...overrides,
});

const ROLES: RoleDto[] = [
  role({
    id: 'r-default',
    name: 'Instance Admin',
    isDefault: true,
    position: 0,
    actions: [
      'READ_INSTANCE_SETTINGS',
      'UPDATE_INSTANCE_SETTINGS',
      'READ_INSTANCE_STATS',
      'MANAGE_USER_STORAGE',
      'READ_USER',
      'UPDATE_USER',
      'BAN_USER',
      'DELETE_USER',
      'READ_INSTANCE_INVITE',
      'CREATE_INSTANCE_INVITE',
      'DELETE_INSTANCE_INVITE',
      'UPDATE_INSTANCE_INVITE',
    ],
  }),
  role(),
  role({ id: 'r-invites', name: 'Invite manager', position: 2, actions: ['READ_INSTANCE_INVITE', 'CREATE_INSTANCE_INVITE'] }),
];

const LONG_ROLES: RoleDto[] = [
  role({ id: 'r-long', name: 'The Role Whose Name Is Far Too Long For The Row It Lives In, Honestly' }),
  ...Array.from({ length: 10 }, (_, index) => role({ id: `r-${index}`, name: `Role ${index + 1}` })),
];

const ROLE_USERS = [
  { userId: 'u-ada', username: 'ada', displayName: 'Ada Lovelace' },
  { userId: 'u-grace', username: 'grace', displayName: 'Grace Hopper' },
];

const storageUser = (overrides: Partial<UserStorageStatsDto> = {}): UserStorageStatsDto => ({
  userId: 'u-ada',
  username: 'ada',
  usedBytes: 512 * MB,
  quotaBytes: 1 * GB,
  fileCount: 12,
  percentUsed: 50,
  ...overrides,
});

const STORAGE_USERS: UserStorageStatsDto[] = [
  storageUser(),
  storageUser({ userId: 'u-grace', username: 'grace', usedBytes: 980 * MB, percentUsed: 95.7 }),
  storageUser({ userId: 'u-banned', username: 'troll', usedBytes: 2 * GB, quotaBytes: 2 * GB, fileCount: 300, percentUsed: 100 }),
  storageUser({ userId: 'u-samira', username: 'samira', usedBytes: 10 * MB, fileCount: 1, percentUsed: 1 }),
];

const LONG_STORAGE_USERS: UserStorageStatsDto[] = [
  storageUser({ userId: 'u-long', username: 'maximilian_the_extraordinarily_long_username', usedBytes: 1023 * MB, percentUsed: 99.9 }),
  ...Array.from({ length: 20 }, (_, index) =>
    storageUser({
      userId: `u-${index}`,
      username: `person-${index + 1}`,
      usedBytes: (index + 1) * 40 * MB,
      percentUsed: (index + 1) * 4.5,
    }),
  ),
];

const STORAGE_STATS: InstanceStorageStatsDto = {
  totalStorageUsedBytes: 4.2 * GB,
  totalFileCount: 128,
  totalUserCount: 13,
  averageStoragePerUserBytes: 320 * MB,
  userStorageDistribution: { under25Percent: 10, under50Percent: 2, under75Percent: 1, under90Percent: 0, over90Percent: 0 },
  storageByType: [
    { type: 'MESSAGE_ATTACHMENT', bytes: 2.1 * GB, count: 80 },
    { type: 'REPLAY_CLIP', bytes: 1.8 * GB, count: 12 },
    { type: 'USER_AVATAR', bytes: 0.3 * GB, count: 36 },
  ],
  defaultQuotaBytes: 5 * GB,
  maxFileSizeBytes: 25 * MB,
  usersApproachingQuota: 0,
  usersOverQuota: 0,
  server: {
    memoryTotalBytes: 16 * GB,
    memoryUsedBytes: 6 * GB,
    memoryFreeBytes: 10 * GB,
    memoryUsedPercent: 37.5,
    cpuCores: 8,
    cpuModel: 'Ladle Sandbox vCPU',
    loadAverage: [0.5, 0.4, 0.3],
    diskTotalBytes: 512 * GB,
    diskUsedBytes: 128 * GB,
    diskFreeBytes: 384 * GB,
    diskUsedPercent: 25,
    platform: 'linux',
    hostname: 'ladle-sandbox',
    uptime: 3 * 86400 + 4 * 3600,
  },
};

const SETTINGS: InstanceSettingsResponseDto = {
  id: 'instance-1',
  name: 'Semaphore Chat',
  description: 'A self-hosted voice and text chat instance.',
  registrationMode: 'INVITE_ONLY',
  defaultStorageQuotaBytes: 50 * GB,
  maxFileSizeBytes: 1024 * MB,
  createdAt: AT,
  updatedAt: AT,
  vapidPublicKey: null,
  vapidSubject: null,
  passwordSignIn: true,
  deviceLinkSignIn: true,
  encryptedDms: false,
};

const statsHandler = (overrides: Record<string, unknown> = {}): HttpHandler =>
  http.get('/api/instance/stats', () =>
    HttpResponse.json({
      totalUsers: 1_234_567,
      totalCommunities: 42,
      totalChannels: 310,
      totalMessages: 166,
      activeInvites: 3,
      bannedUsers: 2,
      ...overrides,
    }),
  );

const storageStatsHandler = (overrides: Partial<InstanceStorageStatsDto> = {}): HttpHandler =>
  http.get('/api/storage/instance', () => HttpResponse.json({ ...STORAGE_STATS, ...overrides }));

const healthHandler = (configured = true): HttpHandler =>
  http.get('/api/livekit/health', () => HttpResponse.json({ status: configured ? 'healthy' : 'unhealthy', configured }));

const usersHandler = (list: AdminUserEntity[]): HttpHandler =>
  http.get('/api/users/admin/list', () => HttpResponse.json({ users: list }));

const communitiesHandler = (list: CommunityStatsDto[]): HttpHandler =>
  http.get('/api/community/admin/list', () => HttpResponse.json({ communities: list }));

const invitesHandler = (list: InviteResponseDto[]): HttpHandler =>
  http.get('/api/invite', () => HttpResponse.json(list));

const rolesHandler = (list: RoleDto[]): HttpHandler =>
  http.get('/api/roles/instance/all', () => HttpResponse.json(list));

const roleUsersHandler = (list: { userId: string; username: string; displayName?: string }[]): HttpHandler =>
  http.get('/api/roles/instance/:roleId/users', () => HttpResponse.json(list));

const storageUsersHandler = (list: UserStorageStatsDto[]): HttpHandler =>
  http.get('/api/storage/users', () => HttpResponse.json({ users: list, total: list.length }));

const settingsHandler = (settings: InstanceSettingsResponseDto = SETTINGS): HttpHandler =>
  http.get('/api/instance/settings', () => HttpResponse.json(settings));

const pending = (path: string): HttpHandler =>
  http.get(path, async () => {
    await delay('infinite');
    return HttpResponse.json({});
  });

const failing = (path: string): HttpHandler =>
  http.get(path, () => HttpResponse.json({ message: 'Server error' }, { status: 500 }));

const ALL_HANDLERS = (): HttpHandler[] => [
  statsHandler(),
  storageStatsHandler(),
  healthHandler(),
  usersHandler(USERS),
  communitiesHandler(COMMUNITIES),
  invitesHandler(INVITES),
  rolesHandler(ROLES),
  roleUsersHandler(ROLE_USERS),
  storageUsersHandler(STORAGE_USERS),
  settingsHandler(),
];

/** Clicks an element (by selector and its own text, or its `aria-label`) once it shows: a state only a click reaches. */
const click = (selector: string, text?: string): DriverStep => () => {
  const element = Array.from(document.querySelectorAll<HTMLElement>(selector)).find(
    (candidate) => text === undefined || candidate.textContent === text || candidate.getAttribute('aria-label') === text,
  );
  if (!element) return false;
  element.click();
  return true;
};

function Clicks({ steps }: { steps: DriverStep[] }): null {
  useDriver([...steps, wait(400)]);
  return null;
}

interface StoryOptions {
  mode?: ModeName;
  handlers?: HttpHandler[];
  clicks?: () => DriverStep[];
  /** A plain member, without instance roles: the page has no access. */
  noAccess?: boolean;
}

const adminStory = (path: string, { mode = 'dark', handlers = [], clicks, noAccess = false }: StoryOptions = {}) =>
  defineComponent(
    noAccess ? plainMemberScenario : bigCommunityScenario,
    () => (
      <Frame mode={mode} path={path}>
        {clicks && <Clicks steps={clicks()} />}
      </Frame>
    ),
    { maxWidth: false, extraHandlers: [...handlers, ...ALL_HANDLERS()] },
  );

function Frame({ mode, path, children }: { mode: ModeName; path: string; children?: JSX.Element | false | undefined }): JSX.Element {
  const root = useRef<HTMLDivElement>(null);
  return (
    <KitFrameStage mode={mode}>
      <IncomingCallProvider>
        <div ref={root} style={{ display: 'contents' }}>
          <LoungeFrame choice={{ route: routeFor(path), params: {} }} rootRef={root} />
        </div>
        {children}
      </IncomingCallProvider>
    </KitFrameStage>
  );
}

const users = (options: StoryOptions = {}) => adminStory(pathFor.users, options);
const communities = (options: StoryOptions = {}) => adminStory(pathFor.communities, options);
const invites = (options: StoryOptions = {}) => adminStory(pathFor.invites, options);
const roles = (options: StoryOptions = {}) => adminStory(pathFor.roles, options);
const storage = (options: StoryOptions = {}) => adminStory(pathFor.storage, options);
const settings = (options: StoryOptions = {}) => adminStory(pathFor.settings, options);

// ── The list and the dashboard ───────────────────────────────────────────────

export const List = adminStory(pathFor.dashboard);
export const ListLight = adminStory(pathFor.dashboard, { mode: 'light' });
export const ListNoPermission = adminStory(pathFor.dashboard, { noAccess: true });

export const Dashboard = adminStory(pathFor.dashboard);
export const DashboardLight = adminStory(pathFor.dashboard, { mode: 'light' });
export const DashboardAttention = adminStory(pathFor.dashboard, {
  handlers: [healthHandler(false), storageStatsHandler({ usersOverQuota: 3, usersApproachingQuota: 2 })],
});
export const DashboardLoading = adminStory(pathFor.dashboard, { handlers: [pending('/api/instance/stats')] });
export const DashboardError = adminStory(pathFor.dashboard, { handlers: [failing('/api/instance/stats')] });
export const DashboardNoPermission = adminStory(pathFor.dashboard, { noAccess: true });

// ── Users ────────────────────────────────────────────────────────────────────

export const Users = users();
export const UsersLight = users({ mode: 'light' });
export const UsersLong = users({ handlers: [usersHandler(LONG_USERS)] });
export const UsersLoading = users({ handlers: [pending('/api/users/admin/list')] });
export const UsersError = users({ handlers: [failing('/api/users/admin/list')] });
export const UsersEmpty = users({ handlers: [usersHandler([])] });
export const UsersNoPermission = users({ noAccess: true });
export const UsersBanDialog = users({
  clicks: () => [click('button', 'Actions for Ada Lovelace'), wait(250), click('[role="menuitem"]', 'Ban user')],
});
export const UsersRolesDialog = users({
  clicks: () => [click('button', 'Actions for Ada Lovelace'), wait(250), click('[role="menuitem"]', 'Instance roles')],
});
export const UsersPasswordDialog = users({
  clicks: () => [click('button', 'Actions for Ada Lovelace'), wait(250), click('[role="menuitem"]', 'Reset password')],
});

// ── Communities ──────────────────────────────────────────────────────────────

export const Communities = communities();
export const CommunitiesLight = communities({ mode: 'light' });
export const CommunitiesLong = communities({ handlers: [communitiesHandler(LONG_COMMUNITIES)] });
export const CommunitiesLoading = communities({ handlers: [pending('/api/community/admin/list')] });
export const CommunitiesError = communities({ handlers: [failing('/api/community/admin/list')] });
export const CommunitiesEmpty = communities({ handlers: [communitiesHandler([])] });
export const CommunitiesNoPermission = communities({ noAccess: true });
export const CommunitiesDeleteDialog = communities({ clicks: () => [click('button', 'Delete Couch Co-op')] });

// ── Invites ──────────────────────────────────────────────────────────────────

export const Invites = invites();
export const InvitesLight = invites({ mode: 'light' });
export const InvitesLong = invites({ handlers: [invitesHandler(LONG_INVITES)] });
export const InvitesLoading = invites({ handlers: [pending('/api/invite')] });
export const InvitesError = invites({ handlers: [failing('/api/invite')] });
export const InvitesEmpty = invites({ handlers: [invitesHandler([])] });
export const InvitesNoPermission = invites({ noAccess: true });
export const InvitesCreateDialog = invites({ clicks: () => [click('button', 'Create invite')] });
export const InvitesDeleteDialog = invites({ clicks: () => [click('button', 'Delete invite abc123')] });

// ── Roles ────────────────────────────────────────────────────────────────────

export const Roles = roles();
export const RolesLight = roles({ mode: 'light' });
export const RolesLong = roles({ handlers: [rolesHandler(LONG_ROLES)] });
export const RolesLoading = roles({ handlers: [pending('/api/roles/instance/all')] });
export const RolesError = roles({ handlers: [failing('/api/roles/instance/all')] });
export const RolesEmpty = roles({ handlers: [rolesHandler([])] });
export const RolesNoPermission = roles({ noAccess: true });
export const RolesDialog = roles({ clicks: () => [click('button', 'Create role')] });
/** A role saved while another admin changed it: the server kept both, and the toast says so. */
export const RolesSaveMerged = roles({
  handlers: [http.put('/api/roles/instance/:roleId', () => HttpResponse.json({ ...ROLES[1], actions: [...ROLES[1].actions, 'READ_INSTANCE_STATS'] }))],
  clicks: () => [click('button', 'Edit Moderator'), wait(300), click('[role="dialog"] button', 'Save changes')],
});
export const RolesDeleteDialog = roles({ clicks: () => [click('button', 'Delete Moderator')] });

// ── Storage ──────────────────────────────────────────────────────────────────

export const Storage = storage();
export const StorageLight = storage({ mode: 'light' });
export const StorageLong = storage({ handlers: [storageUsersHandler(LONG_STORAGE_USERS)] });
export const StorageLoading = storage({ handlers: [pending('/api/storage/users')] });
export const StorageError = storage({ handlers: [failing('/api/storage/users')] });
export const StorageEmpty = storage({ handlers: [storageUsersHandler([])] });
export const StorageNoPermission = storage({ noAccess: true });

// ── Settings ─────────────────────────────────────────────────────────────────

export const Settings = settings();
export const SettingsLight = settings({ mode: 'light' });
export const SettingsLoading = settings({ handlers: [pending('/api/instance/settings')] });
export const SettingsError = settings({ handlers: [failing('/api/instance/settings')] });
export const SettingsNoPermission = settings({ noAccess: true });
// A value over the highest the server takes: the field says the range
export const SettingsUploadTooLarge = settings({ handlers: [settingsHandler({ ...SETTINGS, maxFileSizeBytes: 4096 * MB })] });

// ── Sign-in (the instance's own provider) ────────────────────────────────────

const SIGN_IN: OidcSettingsResponseDto = {
  enabled: true,
  issuerUrl: 'https://auth.example.com/application/o/semaphore/',
  issuer: 'https://auth.example.com/application/o/semaphore/',
  clientId: 'semaphore-chat',
  scopes: 'openid email profile',
  buttonText: 'Sign in with Authentik',
  autoRegister: true,
  autoLaunch: false,
  adminClaim: null,
  publicUrl: 'https://chat.example.com',
  publicUrlFromEnvironment: false,
  redirectUri: 'https://chat.example.com/api/auth/oidc/callback',
  hasClientSecret: true,
  clientSecretUnreadable: false,
  passwordSignIn: true,
  youAreLinked: true,
  accountsWithoutPassword: 4,
};

const LONG_HOST = 'https://single-sign-on.infrastructure.a-rather-long-household-domain-name.example.org';

const oidcHandler = (overrides: Partial<OidcSettingsResponseDto> = {}): HttpHandler =>
  http.get('/api/instance/oidc', () => HttpResponse.json({ ...SIGN_IN, ...overrides }));

const checkHandler = (body: object): HttpHandler => http.post('/api/instance/oidc/check', () => HttpResponse.json(body));

const refusedSave = (message: string): HttpHandler =>
  http.patch('/api/instance/oidc', () => HttpResponse.json({ statusCode: 400, message }, { status: 400 }));

/** Types into the field with this label: React only hears a value set through the input's own setter. */
const typeInto = (label: string, value: string): DriverStep => () => {
  const input = Array.from(document.querySelectorAll<HTMLInputElement>('input')).find((candidate) =>
    Array.from(candidate.labels ?? []).some((entry) => entry.textContent === label),
  );
  if (!input) return false;
  Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')?.set?.call(input, value);
  input.dispatchEvent(new Event('input', { bubbles: true }));
  return true;
};

/** Scrolls the page to its end: the password switch and the server commands are below the fold. */
const toTheEnd: DriverStep = () => {
  const last = Array.from(document.querySelectorAll('h3')).find((heading) => heading.textContent === 'Signing in with a code')
    ?.parentElement;
  last?.scrollIntoView({ block: 'end' });
  return last !== undefined;
};

const signInStory = (options: StoryOptions & { settings?: Partial<OidcSettingsResponseDto> } = {}) =>
  adminStory(pathFor.signIn, {
    ...options,
    handlers: [...(options.handlers ?? []), oidcHandler(options.settings), oidcSettings()],
  });

export const SignIn = signInStory();
export const SignInLight = signInStory({ mode: 'light' });
export const SignInNeverSetUp = signInStory({
  settings: {
    enabled: false,
    issuerUrl: '',
    issuer: null,
    clientId: '',
    buttonText: 'Sign in with your provider',
    publicUrl: null,
    redirectUri: null,
    hasClientSecret: false,
    youAreLinked: false,
    accountsWithoutPassword: 0,
  },
});
export const SignInLong = signInStory({
  settings: {
    issuerUrl: `${LONG_HOST}/application/o/semaphore-chat-production/`,
    clientId: 'semaphore-chat-9f2c41d8a7b64e0f9a1c3d5e7f9b1d3f5a7c9e1b3d5f7a9c1e3b5d7f9a1c3e5b7d',
    buttonText: 'Sign in with the Featherstonehaugh household single sign-on service',
    scopes: 'openid email profile groups offline_access address phone',
    adminClaim: 'https://single-sign-on.example.org/claims/semaphore_role',
    publicUrl: LONG_HOST,
    redirectUri: `${LONG_HOST}/api/auth/oidc/callback`,
  },
});
/** PUBLIC_APP_URL is set, and the saved secret can't be read any more. */
export const SignInUnreadableSecret = signInStory({
  settings: { publicUrlFromEnvironment: true, hasClientSecret: false, clientSecretUnreadable: true },
});
export const SignInLoading = adminStory(pathFor.signIn, { handlers: [pending('/api/instance/oidc'), oidcSettings()] });
export const SignInError = adminStory(pathFor.signIn, { handlers: [failing('/api/instance/oidc'), oidcSettings()] });
export const SignInPasswordSection = signInStory({ clicks: () => [toTheEnd] });
export const SignInPasswordSectionLight = signInStory({ mode: 'light', clicks: () => [toTheEnd] });
/** Signing in with a code switched off (the last group on the page). */
export const SignInCodeOff = signInStory({
  handlers: [http.get('/api/instance/settings', () => HttpResponse.json({ ...SETTINGS, deviceLinkSignIn: false }))],
  clicks: () => [toTheEnd],
});
export const SignInPasswordsOff = signInStory({ settings: { passwordSignIn: false }, clicks: () => [toTheEnd] });
export const SignInNotConnected = signInStory({ settings: { youAreLinked: false }, clicks: () => [toTheEnd] });
export const SignInUnsaved = signInStory({ clicks: () => [typeInto('Client ID', 'semaphore-chat-2')] });
export const SignInNotSignedInYet = signInStory({ settings: { youHaveSignedInWithIt: false }, clicks: () => [toTheEnd] });
export const SignInUnencryptedAllowed = signInStory({ settings: { insecureHttpAllowed: true } });
export const SignInChangeWhilePasswordsOff = signInStory({
  settings: { passwordSignIn: false },
  clicks: () => [typeInto('Client ID', 'semaphore-chat-2'), click('button', 'Save changes')],
});
export const SignInNewIssuer = signInStory({ clicks: () => [typeInto('Issuer URL', 'https://id.example.net/')] });
export const SignInCheckOk = signInStory({
  handlers: [checkHandler({ ok: true, issuer: SIGN_IN.issuer, reportsAuthTime: false })],
  clicks: () => [click('button', 'Check connection')],
});
export const SignInCheckFailed = signInStory({
  handlers: [checkHandler({ ok: false, error: 'The discovery document could not be read (404)' })],
  clicks: () => [click('button', 'Check connection')],
});
export const SignInChecking = signInStory({
  handlers: [http.post('/api/instance/oidc/check', async () => (await delay('infinite'), HttpResponse.json({})))],
  clicks: () => [click('button', 'Check connection')],
});
export const SignInSaved = signInStory({
  handlers: [http.patch('/api/instance/oidc', () => HttpResponse.json({ ...SIGN_IN, buttonText: 'Sign in with Home' }))],
  clicks: () => [typeInto('Button text', 'Sign in with Home'), click('button', 'Save changes')],
});
export const SignInSaving = signInStory({
  handlers: [http.patch('/api/instance/oidc', async () => (await delay('infinite'), HttpResponse.json({})))],
  clicks: () => [typeInto('Button text', 'Sign in with Home'), click('button', 'Save changes')],
});
export const SignInSaveRefused = signInStory({
  handlers: [refusedSave('The provider could not be reached: the address answered 502 Bad Gateway')],
  clicks: () => [typeInto('Client ID', 'other'), click('button', 'Save changes')],
});
export const SignInTurnOffDialog = signInStory({ clicks: () => [click('button', 'Turn off password sign-in')] });
export const SignInTurnOffRefused = signInStory({
  handlers: [refusedSave('Enter the issuer, client id and client secret first')],
  clicks: () => [
    click('button', 'Turn off password sign-in'),
    wait(250),
    click('[role="dialog"] button', 'Turn off password sign-in'),
  ],
});

/** An instance admin with every permission who is not an owner: no Sign-in page in the list, and no access to it. */
export const SignInNotAnOwner = defineComponent(
  plainMemberScenario,
  () => <Frame mode="dark" path={pathFor.signIn} />,
  {
    maxWidth: false,
    extraHandlers: [
      http.get('/api/roles/my/instance', () =>
        HttpResponse.json({ userId: plainMemberScenario.me.id, resourceId: null, resourceType: 'INSTANCE', roles: [ROLES[0]] }),
      ),
      ...ALL_HANDLERS(),
    ],
  },
);

// ── Users who sign in with the provider ──────────────────────────────────────

const PROVIDER_USERS: AdminUserEntity[] = [
  adminUser({ id: 'me', username: 'alexk', displayName: 'Alex Kim', role: 'OWNER', linked: true }),
  adminUser({ id: 'u-ada', username: 'ada', displayName: 'Ada Lovelace', linked: true, hasPassword: false }),
  adminUser({ id: 'u-grace', username: 'grace', displayName: 'Grace Hopper', linked: true }),
  adminUser({ id: 'u-long', username: 'maximilian_the_extraordinarily_long_username', displayName: 'Maximilian', hasPassword: false }),
  adminUser({ id: 'u-samira', username: 'samira', displayName: 'Samira' }),
  adminUser({ id: 'u-bo', username: 'bo', displayName: 'Bo', banned: true, linked: true }),
];

const providerUsers = (clicks?: () => DriverStep[], passwordSignIn = true) =>
  users({ handlers: [usersHandler(PROVIDER_USERS), oidcSettings({ passwordSignIn })], clicks });

const removeLink = (): DriverStep[] => [
  click('button', 'Actions for Ada Lovelace'),
  wait(250),
  click('[role="menuitem"]', 'Remove provider link'),
];

export const UsersWithProvider = providerUsers();
export const UsersWithProviderMenu = providerUsers(() => [click('button', 'Actions for Ada Lovelace')]);
export const UsersRemoveLinkDialog = providerUsers(removeLink);
export const UsersRemoveLinkDialogPasswordsOff = providerUsers(removeLink, false);
export const UsersRemoveLinkDialogPasswordsOffWithPassword = providerUsers(
  () => [click('button', 'Actions for Grace Hopper'), wait(250), click('[role="menuitem"]', 'Remove provider link')],
  false,
);
export const UsersPasswordSetWhilePasswordsOff = users({
  handlers: [
    usersHandler(PROVIDER_USERS),
    oidcSettings({ passwordSignIn: false }),
    http.patch('/api/users/admin/:id/password', () => HttpResponse.json(PROVIDER_USERS[1])),
  ],
  clicks: () => [
    click('button', 'Actions for Ada Lovelace'),
    wait(250),
    click('[role="menuitem"]', 'Reset password'),
    wait(250),
    click('[role="dialog"] button', 'Generate a password'),
    click('[role="dialog"] button', 'Reset password'),
  ],
});
export const UsersDeleteDialogWithProvider = providerUsers(() => [
  click('button', 'Actions for Ada Lovelace'),
  wait(250),
  click('[role="menuitem"]', 'Delete user'),
]);

// A phone's list is one pane: the pages, then the one chosen.
export const ListPhone = adminStory(pathFor.dashboard);
ListPhone.meta = { viewports: ['phone'] };
export const UsersPhone = users();
UsersPhone.meta = { viewports: ['phone'] };
export const DashboardPhone = adminStory(pathFor.dashboard);
DashboardPhone.meta = { viewports: ['phone'] };

// The scenarios above carry the users' pictures; no avatar file ids are used here.
