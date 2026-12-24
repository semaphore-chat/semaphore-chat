/**
 * The registry of routes the shell ("the Lounge") shows, at every width. The only signed-in pages not listed here
 * are the debug pages, which show without the shell (`chooseShell`).
 *
 * Eager and tiny on purpose: it imports types only. Each screen is its own
 * lazy chunk under shell/lounge/screens/, loaded through `load`, so nothing of
 * the kit (or its fonts) reaches the first page load.
 *
 * The shell has its own call surface (R8 closed): the frame's call slot
 * shows the call bar (shell/lounge/pieces/call), the call's video with Watch /
 * Stop watching (shell/lounge/call/surface, its own lazy chunk), and the voice
 * notice. So a three-islands screen never strands a call's video.
 *
 * Every `/__lounge...` path is a test fixture: without an explicit `?design=lounge` it is not found, and only a
 * fixture's descriptor may set `links`.
 */
import type { LoungeScreen } from './lounge/screen';

export type { LoungeParams, LoungeScreen, LoungeScreenProps } from './lounge/screen';

export interface LoungeRoute {
  /**
   * Absolute pattern, also present in routes.tsx. Matched as a whole path and ranked as React Router
   * ranks (`chooseShell`), so
   * "/community/:id" never matches ".../channel/:cid" and never takes "/community/create".
   */
  readonly path: string;
  /**
   * The screen module, under shell/lounge/screens/. One chunk per screen. Its default export is the
   * screen's descriptor (shell/lounge/screen.ts): the template and the screen's parts.
   */
  readonly load: () => Promise<{ default: LoungeScreen }>;
}

/** The path of the marker screen: a test fixture. */
export const LOUNGE_MARKER_PATH = '/__lounge';

/** Every test fixture's path starts with this. */
export const LOUNGE_FIXTURE_PREFIX = '/__lounge';

/**
 * A hidden three-islands fixture: a community's dock, left island, members, call slot and banners on real
 * data around a placeholder centre (shell/lounge/screens/CommunityFixtureScreen).
 */
export const LOUNGE_COMMUNITY_FIXTURE_PATH = '/__lounge/community/:communityId';

/** The community fixture's path for one community. */
export function loungeCommunityFixturePath(communityId: string): string {
  return `/__lounge/community/${communityId}`;
}

/**
 * A hidden chat fixture: the new shell's text channel chat inside the community's frame, reached from the community
 * fixture's channel rows. The same screen as the real `CHANNEL_CHAT_PATH`, with the fixtures' links.
 */
export const LOUNGE_CHAT_FIXTURE_PATH = '/__lounge/community/:communityId/channel/:channelId';

/** The chat fixture's path for one channel. */
export function loungeChatFixturePath(communityId: string, channelId: string): string {
  return `/__lounge/community/${communityId}/channel/${channelId}`;
}

/** A hidden settings fixture (the `settings` template around placeholder sections): the list of sections. */
export const LOUNGE_SETTINGS_FIXTURE_PATH = '/__lounge/settings';

/** The settings fixture's section path. */
export const LOUNGE_SETTINGS_SECTION_FIXTURE_PATH = '/__lounge/settings/:section';

/** The settings fixture's path for one section. */
export function loungeSettingsFixturePath(section: string): string {
  return `/__lounge/settings/${section}`;
}

/**
 * A hidden stage fixture (the `stage` template around a placeholder room): a voice channel's room in the community's
 * frame.
 */
export const LOUNGE_STAGE_FIXTURE_PATH = '/__lounge/community/:communityId/room/:channelId';

/** The stage fixture's path for one room. */
export function loungeStageFixturePath(communityId: string, channelId: string): string {
  return `/__lounge/community/${communityId}/room/${channelId}`;
}

/**
 * The community home: the community's channels and rooms. At compact and wide its centre redirects to the last (or
 * first) text channel (`CommunityRedirect`).
 */
export const COMMUNITY_HOME_PATH = '/community/:communityId';

/**
 * A channel's route. The new shell's at every width, whatever the channel's type: the screen picks a text channel's
 * chat or a voice channel's room by the channel's type (`ChannelChatScreen`).
 */
export const CHANNEL_CHAT_PATH = '/community/:communityId/channel/:channelId';

/**
 * A channel's message search (`ChannelSearchScreen`) at every width: a full-screen search on a phone, the centre
 * island beside the community's list at compact and wide. A phone's channel header opens it; at compact and wide the
 * chat's own search panel stays in the right region.
 */
export const CHANNEL_SEARCH_PATH = '/community/:communityId/channel/:channelId/search';

/**
 * The communities list (`CommunitiesScreen`): the user's communities and, for an instance admin, the ones they are
 * not in, with create and join-with-an-invite actions.
 */
export const COMMUNITIES_PATH = '/communities';

/**
 * The Lounge's not-found screen (the old router's `*`). It is the new shell only for a path neither shell serves: a
 * known old-shell route stays classic (`chooseShell` checks `src/data/appRoutes`), and the fixtures below stay out.
 */
export const NOT_FOUND_PATH = '*';

/**
 * The inbox (C4 I1a): conversations and mentions in the left island, All / Messages (`?tab=messages`) / Mentions.
 * The dock's Inbox leads here. A conversation is its own route below.
 */
export const INBOX_PATH = '/direct-messages';

/**
 * A conversation (C4 I2b): the chat on the three islands, the inbox beside it and the other person's profile (or a
 * group's members) in the right island. The conversation's call shows inline at its top (C4 V3d).
 */
export const DM_CONVERSATION_PATH = '/direct-messages/:dmGroupId';

/** The old notifications page, now the inbox's Mentions tab (as Discord's inbox). */
export const MENTIONS_PATH = '/notifications';

/**
 * The Friends page (C4 I3, `FriendsScreen`): Online / All (`?tab=all`) / Pending / Blocked, and Add friend
 * (`?add=1`). The inbox's Friends entry leads here; the old shell keeps the same path.
 */
export const FRIENDS_PATH = '/friends';

/** The user's settings (`UserSettingsScreen`): the list of sections. */
export const USER_SETTINGS_PATH = '/settings';

/** One section of the user's settings (`/settings/voice` included, U1b). */
export const USER_SETTINGS_SECTION_PATH = '/settings/:section';

/**
 * The app's start (#848 C5): the inbox, which replaces it (`RedirectScreens`). Sign-in, leaving a community, the
 * PWA's start URL and notifications with no target land here.
 */
export const HOME_PATH = '/';

/** The classic own-profile addresses: Settings > Profile replaces them. */
export const OWN_PROFILE_PATH = '/profile';
export const OWN_PROFILE_EDIT_PATH = '/profile/edit';

/** A person's profile by address (`ProfileScreen`); your own id is Settings > Profile. */
export const USER_PROFILE_PATH = '/profile/:userId';

/** The classic community settings address: replaced by the section its `?tab=` names (`RedirectScreens`). */
export const COMMUNITY_EDIT_PATH = '/community/:communityId/edit';

/**
 * A community's settings (C4 U3a, `CommunitySettingsScreen`): the list of sections. The old shell shows the same
 * path as its community settings page (`EditCommunityPage`).
 */
export const COMMUNITY_SETTINGS_PATH = '/community/:communityId/settings';

/** One section of a community's settings. */
export const COMMUNITY_SETTINGS_SECTION_PATH = '/community/:communityId/settings/:section';

/** A community's settings, or one of its sections. */
export function communitySettingsPath(communityId: string, section?: string): string {
  return section === undefined ? `/community/${communityId}/settings` : `/community/${communityId}/settings/${section}`;
}

/**
 * Create a community (C4 U3a, `CreateCommunityScreen`). A static path: it outranks `COMMUNITY_HOME_PATH`
 * (`/community/:communityId`) as in the old router.
 */
export const CREATE_COMMUNITY_PATH = '/community/create';

/**
 * Instance administration (#848 C4): `/admin` is the Dashboard, and each page is its own path, as the classic
 * AdminLayout's nav has them. The old shell keeps the same paths for the design off (`routes.tsx`'s admin routes).
 */
export const INSTANCE_ADMIN_PATH = '/admin';

export const INSTANCE_ADMIN_USERS_PATH = '/admin/users';

export const INSTANCE_ADMIN_COMMUNITIES_PATH = '/admin/communities';

export const INSTANCE_ADMIN_INVITES_PATH = '/admin/invites';

export const INSTANCE_ADMIN_ROLES_PATH = '/admin/roles';

export const INSTANCE_ADMIN_STORAGE_PATH = '/admin/storage';

export const INSTANCE_ADMIN_SETTINGS_PATH = '/admin/settings';

export const LOUNGE_ROUTES: readonly LoungeRoute[] = [
  {
    path: LOUNGE_MARKER_PATH,
    load: () => import('./lounge/screens/MarkerScreen'),
  },
  {
    path: LOUNGE_COMMUNITY_FIXTURE_PATH,
    load: () => import('./lounge/screens/CommunityFixtureScreen'),
  },
  {
    path: LOUNGE_CHAT_FIXTURE_PATH,
    load: () => import('./lounge/screens/ChatFixtureScreen'),
  },
  {
    path: LOUNGE_SETTINGS_FIXTURE_PATH,
    load: () => import('./lounge/screens/SettingsFixtureScreen'),
  },
  {
    path: LOUNGE_SETTINGS_SECTION_FIXTURE_PATH,
    load: () => import('./lounge/screens/SettingsFixtureScreen').then((m) => ({ default: m.settingsFixtureSectionScreen })),
  },
  {
    path: LOUNGE_STAGE_FIXTURE_PATH,
    load: () => import('./lounge/screens/StageFixtureScreen'),
  },
  {
    path: COMMUNITY_HOME_PATH,
    load: () => import('./lounge/screens/CommunityHomeScreen'),
  },
  {
    path: CHANNEL_CHAT_PATH,
    load: () => import('./lounge/screens/ChannelChatScreen'),
  },
  {
    path: CHANNEL_SEARCH_PATH,
    load: () => import('./lounge/screens/ChannelSearchScreen'),
  },
  {
    path: USER_SETTINGS_PATH,
    load: () => import('./lounge/screens/UserSettingsScreen'),
  },
  {
    path: USER_SETTINGS_SECTION_PATH,
    load: () => import('./lounge/screens/UserSettingsScreen').then((m) => ({ default: m.userSettingsSectionScreen })),
  },
  {
    path: INBOX_PATH,
    load: () => import('./lounge/screens/InboxScreen'),
  },
  {
    path: DM_CONVERSATION_PATH,
    load: () => import('./lounge/screens/DmConversationScreen'),
  },
  {
    path: MENTIONS_PATH,
    load: () => import('./lounge/screens/InboxScreen').then((m) => ({ default: m.mentionsScreen })),
  },
  {
    path: FRIENDS_PATH,
    load: () => import('./lounge/screens/FriendsScreen'),
  },
  {
    path: COMMUNITY_SETTINGS_PATH,
    load: () => import('./lounge/screens/CommunitySettingsScreen'),
  },
  {
    path: COMMUNITY_SETTINGS_SECTION_PATH,
    load: () =>
      import('./lounge/screens/CommunitySettingsScreen').then((m) => ({ default: m.communitySettingsSectionScreen })),
  },
  {
    path: CREATE_COMMUNITY_PATH,
    load: () => import('./lounge/screens/CreateCommunityScreen'),
  },
  {
    path: INSTANCE_ADMIN_PATH,
    load: () => import('./lounge/screens/InstanceAdminScreen'),
  },
  {
    path: INSTANCE_ADMIN_USERS_PATH,
    load: () => import('./lounge/screens/InstanceAdminScreen').then((m) => ({ default: m.instanceAdminUsersScreen })),
  },
  {
    path: INSTANCE_ADMIN_COMMUNITIES_PATH,
    load: () =>
      import('./lounge/screens/InstanceAdminScreen').then((m) => ({ default: m.instanceAdminCommunitiesScreen })),
  },
  {
    path: INSTANCE_ADMIN_INVITES_PATH,
    load: () => import('./lounge/screens/InstanceAdminScreen').then((m) => ({ default: m.instanceAdminInvitesScreen })),
  },
  {
    path: INSTANCE_ADMIN_ROLES_PATH,
    load: () => import('./lounge/screens/InstanceAdminScreen').then((m) => ({ default: m.instanceAdminRolesScreen })),
  },
  {
    path: INSTANCE_ADMIN_STORAGE_PATH,
    load: () => import('./lounge/screens/InstanceAdminScreen').then((m) => ({ default: m.instanceAdminStorageScreen })),
  },
  {
    path: INSTANCE_ADMIN_SETTINGS_PATH,
    load: () => import('./lounge/screens/InstanceAdminScreen').then((m) => ({ default: m.instanceAdminSettingsScreen })),
  },
  {
    path: COMMUNITIES_PATH,
    load: () => import('./lounge/screens/CommunitiesScreen'),
  },
  {
    path: HOME_PATH,
    load: () => import('./lounge/screens/RedirectScreens'),
  },
  {
    path: OWN_PROFILE_PATH,
    load: () => import('./lounge/screens/RedirectScreens').then((m) => ({ default: m.ownProfileScreen })),
  },
  {
    path: OWN_PROFILE_EDIT_PATH,
    load: () => import('./lounge/screens/RedirectScreens').then((m) => ({ default: m.ownProfileScreen })),
  },
  {
    path: USER_PROFILE_PATH,
    load: () => import('./lounge/screens/ProfileScreen'),
  },
  {
    path: COMMUNITY_EDIT_PATH,
    load: () => import('./lounge/screens/RedirectScreens').then((m) => ({ default: m.communityEditScreen })),
  },
  {
    path: NOT_FOUND_PATH,
    load: () => import('./lounge/screens/NotFoundScreen'),
  },
];
