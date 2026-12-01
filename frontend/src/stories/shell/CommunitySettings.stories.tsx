/**
 * A community's settings in the new shell (`/community/:communityId/settings`, `.../settings/:section`;
 * shell/lounge/screens/CommunitySettingsScreen.tsx) in the real Lounge frame (#848 C4, U3a): Overview and Invites on the
 * `settings` template with their loading, error, empty and long states, the dialogs (create and delete an invite,
 * delete the community), the nav for each kind of manager, and create community (`/community/create`). Part 2: Channels
 * (the list, its row actions per permission, create, delete and the channel editor's General, Permissions and Webhooks
 * tabs) and Private channels (members, remove, the add-members sheet).
 */
import { useRef, type JSX } from 'react';
import { delay, http, HttpResponse, type HttpHandler } from 'msw';
import { IncomingCallProvider } from '../../contexts/IncomingCallContext';
import {
  COMMUNITY_SETTINGS_PATH,
  COMMUNITY_SETTINGS_SECTION_PATH,
  CREATE_COMMUNITY_PATH,
  LOUNGE_ROUTES,
} from '../../shell/loungeRoutes';
import { LoungeFrame } from '../../shell/lounge/frame/LoungeFrame';
import type { ModeName } from '../../theme/derive/derivePalette';
import { defineComponent } from '../fixtures/componentStory';
import { KitFrameStage } from '../fixtures/kitStory';
import { bigCommunityScenario } from '../fixtures/scenarios';
import { LOUNGE_COMMUNITY_ID, loungeCommunityHandlers } from '../fixtures/loungeCommunityHandlers';
import { avatarFileId, bannerFileId } from '../fixtures/avatars';
import { RoomContext } from '../../contexts/RoomContextDef';
import { SpeakingProvider } from '../../contexts/SpeakingContext';
import { channelVoiceState, createMediaRoom } from '../fixtures/edge/voice';
import { useDriver, wait, type DriverStep } from '../fixtures/edge/chat';

const listRoute = LOUNGE_ROUTES.find((route) => route.path === COMMUNITY_SETTINGS_PATH)!;
const sectionRoute = LOUNGE_ROUTES.find((route) => route.path === COMMUNITY_SETTINGS_SECTION_PATH)!;
const createRoute = LOUNGE_ROUTES.find((route) => route.path === CREATE_COMMUNITY_PATH)!;

const me = bigCommunityScenario.me;
const AT = '2026-01-01T00:00:00.000Z';
const hoursFromNow = (hours: number) => new Date(Date.now() + hours * 3_600_000).toISOString();

/** Everything a community admin holds (the default Community Admin role, roughly). */
const ADMIN = [
  'UPDATE_COMMUNITY',
  'DELETE_COMMUNITY',
  'CREATE_CHANNEL',
  'UPDATE_CHANNEL',
  'DELETE_CHANNEL',
  'CREATE_ROLE',
  'UPDATE_ROLE',
  'DELETE_ROLE',
  'MANAGE_EMOJIS',
  'CREATE_SOUNDBOARD_SOUND',
  'DELETE_SOUNDBOARD_SOUND',
  'CREATE_ALIAS_GROUP',
  'UPDATE_ALIAS_GROUP',
  'DELETE_ALIAS_GROUP',
  'UPDATE_MEMBER',
  'DELETE_MEMBER',
  'CREATE_INVITE',
  'DELETE_INVITE',
  'VIEW_BAN_LIST',
  'TIMEOUT_USER',
  'CREATE_MEMBER',
  'MANAGE_WEBHOOKS',
  'MANAGE_CHANNEL_PERMISSIONS',
];

const roles = (actions: string[]) =>
  http.get('/api/roles/my/community/:communityId', () =>
    HttpResponse.json({ resourceType: 'COMMUNITY', userId: me.id, resourceId: LOUNGE_COMMUNITY_ID, roles: [{ id: 'r-1', name: 'Role', actions }] }),
  );
const instanceRoles = (actions: string[]) =>
  http.get('/api/roles/my/instance', () =>
    HttpResponse.json({ resourceType: 'INSTANCE', userId: me.id, resourceId: null, roles: [{ id: 'r-i', name: 'User', actions }] }),
  );

const community = (overrides: Record<string, unknown> = {}) => ({
  id: LOUNGE_COMMUNITY_ID,
  name: 'Couch Co-op',
  description: 'Weeknight co-op, clips and the occasional speedrun. Be kind, mute when you eat.',
  avatar: avatarFileId('couch', 'CC'),
  banner: bannerFileId('couch'),
  createdAt: AT,
  ...overrides,
});
const communityHandler = (overrides: Record<string, unknown> = {}) =>
  http.get(`/api/community/${LOUNGE_COMMUNITY_ID}`, () => HttpResponse.json(community(overrides)));

const person = (id: string, username: string, displayName: string | null = null) => ({ id, username, displayName });
const invite = (code: string, overrides: Record<string, unknown> = {}) => ({
  id: `i-${code}`,
  code,
  createdById: me.id,
  maxUses: null,
  uses: 0,
  validUntil: null,
  createdAt: AT,
  disabled: false,
  createdBy: person(me.id, me.username),
  defaultCommunities: [{ id: `d-${code}`, communityId: LOUNGE_COMMUNITY_ID }],
  usages: [],
  ...overrides,
});
const INVITES = [
  invite('k7Qp2xRz', { uses: 3, maxUses: 10, validUntil: hoursFromNow(24 * 6 + 2) }),
  invite('gameNight', { createdById: 'u-samira', createdBy: person('u-samira', 'samira', 'Samira'), uses: 14, validUntil: null }),
  invite('Zx81aaQ0', { createdById: 'u-dropbear', createdBy: person('u-dropbear', 'dropbear'), uses: 1, maxUses: 1 }),
  invite('oldOne22', { uses: 2, validUntil: hoursFromNow(-30) }),
];
const invitesHandler = (list: unknown[]) => http.get('/api/invite', () => HttpResponse.json(list));

const pending = (path: string) =>
  http.get(path, async () => {
    await delay('infinite');
    return HttpResponse.json({});
  });
const failing = (path: string) => http.get(path, () => HttpResponse.json({ message: 'Server error' }, { status: 500 }));

const inCallRoom = createMediaRoom({ user: me }, [], {});
const inCallState = channelVoiceState(
  { id: 'vc-squad', name: 'Squad Up', communityId: LOUNGE_COMMUNITY_ID },
  { watchingScreenShares: new Set(), watchingCameras: new Set() },
);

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
  actions?: string[];
  inCall?: boolean;
  /** Clicks to make once each target shows (the unsaved bar, a dialog). */
  clicks?: () => DriverStep[];
}

const settingsStory = (section: string | null, { mode = 'dark', handlers = [], actions = ADMIN, inCall = false, clicks }: StoryOptions = {}) =>
  defineComponent(
    bigCommunityScenario,
    () => {
      const choice =
        section === null
          ? ({ kind: 'lounge', route: listRoute, params: { communityId: LOUNGE_COMMUNITY_ID } } as const)
          : ({ kind: 'lounge', route: sectionRoute, params: { communityId: LOUNGE_COMMUNITY_ID, section } } as const);
      const frame = (
        <Frame mode={mode} choice={choice}>
          {clicks && <Clicks steps={clicks()} />}
        </Frame>
      );
      return inCall ? (
        <RoomContext.Provider value={{ room: inCallRoom, setRoom: () => {}, getRoom: () => inCallRoom }}>
          <SpeakingProvider>{frame}</SpeakingProvider>
        </RoomContext.Provider>
      ) : (
        frame
      );
    },
    {
      maxWidth: false,
      extraHandlers: [
        ...handlers,
        roles(actions),
        instanceRoles([]),
        communityHandler(),
        invitesHandler(INVITES),
        ...loungeCommunityHandlers,
      ],
      ...(inCall ? { voiceState: inCallState } : {}),
    },
  );

const createStory = ({ mode = 'dark', handlers = [], clicks }: StoryOptions = {}) =>
  defineComponent(
    bigCommunityScenario,
    () => (
      <Frame mode={mode} choice={{ kind: 'lounge', route: createRoute, params: {} }}>
        {clicks && <Clicks steps={clicks()} />}
      </Frame>
    ),
    { maxWidth: false, extraHandlers: [...handlers, instanceRoles(['CREATE_COMMUNITY']), ...loungeCommunityHandlers] },
  );

function Frame({
  mode,
  choice,
  children,
}: {
  mode: ModeName;
  choice: Parameters<typeof LoungeFrame>[0]['choice'];
  children?: JSX.Element | false | undefined;
}): JSX.Element {
  const root = useRef<HTMLDivElement>(null);
  return (
    <KitFrameStage mode={mode}>
      <IncomingCallProvider>
        <div ref={root} style={{ display: 'contents' }}>
          <LoungeFrame choice={choice} rootRef={root} />
        </div>
        {children}
      </IncomingCallProvider>
    </KitFrameStage>
  );
}

/** The list path, as a community admin: a phone shows the sections (Back first, Delete community last); wider, Overview beside them. */
export const List = settingsStory(null);

/** Overview: the picture, the banner, the name and the description. */
export const Overview = settingsStory('overview');

/** Overview, light. */
export const OverviewLight = settingsStory('overview', { mode: 'light' });

/** Overview with one change (the picture removed): the unsaved-changes bar. */
export const OverviewUnsaved = settingsStory('overview', { clicks: () => [click('button', 'Remove picture')] });

/** Overview with a change, after trying to leave: the bar says "Careful". */
export const OverviewFlagged = settingsStory('overview', {
  clicks: () => [click('button', 'Remove picture'), wait(200), click('nav button', 'Invites')],
});

/** Overview of a community with no picture and no banner: Upload buttons, no Remove. */
export const OverviewNoPictures = settingsStory('overview', { handlers: [communityHandler({ avatar: null, banner: null, description: null })] });

/** Overview with a long name and the longest description. */
export const OverviewLongText = settingsStory('overview', {
  handlers: [
    communityHandler({
      name: 'The Extremely Long-Named Saturday Morning Cartoon Appreciation Society and Snack Bar',
      description: 'Every Saturday we watch, argue and rank. '.repeat(12).trim(),
    }),
  ],
});

/** Overview while the community loads. */
export const OverviewLoading = settingsStory('overview', { handlers: [pending(`/api/community/${LOUNGE_COMMUNITY_ID}`)] });

/** Overview that failed to load, with Try again. */
export const OverviewError = settingsStory('overview', { handlers: [failing(`/api/community/${LOUNGE_COMMUNITY_ID}`)] });

/** Invites: active, never-expiring, used-up and expired links, mine and others'. */
export const Invites = settingsStory('invites');

/** Invites, light. */
export const InvitesLight = settingsStory('invites', { mode: 'light' });

/** Invites with none yet. */
export const InvitesEmpty = settingsStory('invites', { handlers: [invitesHandler([])] });

/** Invites while they load. */
export const InvitesLoading = settingsStory('invites', { handlers: [pending('/api/invite')] });

/** Invites that failed to load. */
export const InvitesError = settingsStory('invites', { handlers: [failing('/api/invite')] });

/** Invites made by people with long names: the creator cell cuts. */
export const InvitesLongNames = settingsStory('invites', {
  handlers: [
    invitesHandler([
      invite('aaaaBBBB', {
        createdById: 'u-long',
        createdBy: person('u-long', 'maximilian_the_extraordinarily_long_username', 'Maximilian Alexander von Extraordinarily-Long'),
        uses: 120,
        maxUses: 1000,
        validUntil: hoursFromNow(0.5),
      }),
      ...INVITES,
    ]),
  ],
});

/** Create invite: Discord's two questions. */
export const InviteCreate = settingsStory('invites', { clicks: () => [click('button', 'Create invite')] });

/** Create invite, done: the new link with Copy link. */
export const InviteCreated = settingsStory('invites', {
  handlers: [http.post('/api/invite', () => HttpResponse.json(invite('n3wL1nk9'), { status: 201 }))],
  clicks: () => [click('button', 'Create invite'), wait(300), click('[role="dialog"] button', 'Create invite')],
});

/** Delete an invite: the question. */
export const InviteDelete = settingsStory('invites', { clicks: () => [click('button', 'Delete invite k7Qp2xRz')] });

/** Delete community: the name typed to confirm. */
export const DeleteCommunity = settingsStory('overview', { clicks: () => [click('nav button', 'Delete community')] });

/** Someone who may only invite: the Invites section alone, no Delete community. */
export const InvitesOnly = settingsStory(null, { actions: ['CREATE_INVITE'] });

/** Someone who may manage roles and emoji only: their rows open the classic page; Overview is not theirs. */
export const ClassicSectionsOnly = settingsStory(null, { actions: ['UPDATE_ROLE', 'MANAGE_EMOJIS'] });

/** A member with nothing to manage who followed a link here. */
export const NoAccess = settingsStory(null, { actions: ['READ_MEMBER'] });

/** In a call: the call bar stays under the sections. */
export const InCall = settingsStory('invites', { inCall: true });

/** Create a community: the form. */
export const CreateCommunity = createStory();

/** Create a community, light. */
export const CreateCommunityLight = createStory({ mode: 'light' });

/** Create a community with no name: what it says. */
export const CreateCommunityInvalid = createStory({ clicks: () => [click('button', 'Create community')] });

/** Create a community without the permission to. */
export const CreateCommunityNotAllowed = defineComponent(
  bigCommunityScenario,
  () => <Frame mode="dark" choice={{ kind: 'lounge', route: createRoute, params: {} }} />,
  { maxWidth: false, extraHandlers: [instanceRoles([]), ...loungeCommunityHandlers] },
);

// ---------------------------------------------------------------------------------------------------------------
// Part 2: Channels and Private channels

const CHANNELS_URL = `/api/channels/community/${LOUNGE_COMMUNITY_ID}`;
const adminChannel = (id: string, name: string, type: 'TEXT' | 'VOICE', position: number, isPrivate = false, preset = 'NORMAL') => ({
  id,
  name,
  communityId: LOUNGE_COMMUNITY_ID,
  type,
  isPrivate,
  createdAt: AT,
  position,
  slowmodeSeconds: 0,
  preset,
});
const ADMIN_CHANNELS = [
  adminChannel('ch-general', 'general', 'TEXT', 0),
  adminChannel('ch-news', 'announcements', 'TEXT', 1, false, 'ANNOUNCEMENT'),
  adminChannel('ch-clips', 'clips', 'TEXT', 2),
  adminChannel('ch-mods', 'mod-room', 'TEXT', 3, true),
  adminChannel('ch-memes', 'memes', 'TEXT', 4),
  adminChannel('vc-squad', 'Squad Up', 'VOICE', 0),
  adminChannel('vc-staff', 'Staff huddle', 'VOICE', 1, true),
  adminChannel('vc-afk', 'AFK', 'VOICE', 2),
];
const channelsHandler = (list: unknown[]) => http.get(CHANNELS_URL, () => HttpResponse.json(list));
const LONG_CHANNEL = 'the-channel-with-a-name-so-long-it-has-to-cut-somewhere-before-the-buttons-at-the-end-of-the-row';
const MANY_CHANNELS = [
  adminChannel('ch-long', LONG_CHANNEL, 'TEXT', 0, true),
  ...Array.from({ length: 24 }, (_, i) => adminChannel(`ch-${i}`, `channel-${i + 1}`, 'TEXT', i + 1, i % 5 === 0)),
  adminChannel('vc-long', 'The voice room with a name far too long for the row it lives in, honestly', 'VOICE', 0),
  ...Array.from({ length: 8 }, (_, i) => adminChannel(`vc-${i}`, `Room ${i + 1}`, 'VOICE', i + 1, i === 3)),
];

/** The edit dialog's permission data: the community's roles, overwrites and the user's channel capabilities. */
const STORY_ROLES = [
  { id: 'r-admin', name: 'Admin', position: 1, isDefault: false, createdAt: AT, actions: ADMIN },
  { id: 'r-mod', name: 'Moderator', position: 5, isDefault: false, createdAt: AT, actions: ['CREATE_MESSAGE', 'MANAGE_CHANNEL_PERMISSIONS', 'CREATE_REACTION', 'ATTACH_FILES'] },
  { id: 'r-host', name: 'Event host', position: 10, isDefault: false, createdAt: AT, actions: ['CREATE_MESSAGE', 'CREATE_REACTION'] },
  { id: 'r-member', name: 'Member', position: 100, isDefault: true, createdAt: AT, actions: ['CREATE_MESSAGE', 'CREATE_REACTION', 'ATTACH_FILES'] },
];
const myRoles = (actions: string[]) =>
  http.get('/api/roles/my/community/:communityId', () =>
    HttpResponse.json({
      resourceType: 'COMMUNITY',
      userId: me.id,
      resourceId: LOUNGE_COMMUNITY_ID,
      roles: [{ id: 'r-admin', name: 'Admin', position: 1, isDefault: false, createdAt: AT, actions }],
    }),
  );
const permissionHandlers = (overwrites: unknown[] = []): HttpHandler[] => [
  http.get(`${CHANNELS_URL}/permissions/me`, () =>
    HttpResponse.json({
      communityId: LOUNGE_COMMUNITY_ID,
      channels: ADMIN_CHANNELS.map((c) => ({
        channelId: c.id,
        view: true, post: true, attach: true, react: true, threadReply: true, connect: true, speak: true,
        video: true, share: true, managePermissions: true, pin: true, deleteAny: true, seeRemoved: true,
        timedOutUntil: null, postingRoleNames: [],
      })),
    }),
  ),
  http.get(`/api/roles/community/${LOUNGE_COMMUNITY_ID}`, () => HttpResponse.json({ communityId: LOUNGE_COMMUNITY_ID, roles: STORY_ROLES })),
  http.get('/api/channels/:id/overwrites', ({ params }) => HttpResponse.json({ channelId: params.id, preset: 'NORMAL', overwrites })),
  http.get('/api/channels/:channelId/webhooks', () =>
    HttpResponse.json([
      { id: 'w-ci', name: 'CI bot', channelId: 'ch-general', avatarUrl: null, createdAt: AT },
      { id: 'w-rss', name: 'Patch notes feed', channelId: 'ch-general', avatarUrl: null, createdAt: AT },
    ]),
  ),
];
const READ_ONLY_OVERWRITES = [
  { targetType: 'EVERYONE', roleId: null, allow: [], deny: ['CREATE_MESSAGE', 'ATTACH_FILES', 'CREATE_REACTION'] },
  { targetType: 'ROLE', roleId: 'r-admin', allow: ['CREATE_MESSAGE', 'ATTACH_FILES', 'CREATE_REACTION'], deny: [] },
  { targetType: 'ROLE', roleId: 'r-mod', allow: ['CREATE_MESSAGE', 'ATTACH_FILES', 'CREATE_REACTION'], deny: [] },
];
const CUSTOM_OVERWRITES = [
  { targetType: 'EVERYONE', roleId: null, allow: [], deny: ['SPEAK', 'VIDEO'] },
  { targetType: 'ROLE', roleId: 'r-host', allow: ['SPEAK', 'VIDEO', 'SCREEN_SHARE'], deny: [] },
];

const memberRow = (userId: string, username: string, displayName: string | null = null) => ({
  id: `cm-${userId}`,
  userId,
  channelId: 'ch-mods',
  joinedAt: AT,
  user: { id: userId, username, displayName, avatarUrl: null, bannerUrl: null, lastSeen: null, bio: null, status: null, role: 'USER' },
});
const channelMembersHandler = (list: unknown[]) => http.get('/api/channel-membership/channel/:channelId', () => HttpResponse.json(list));
const PRIVATE_MEMBERS = [memberRow('me', 'alexk'), memberRow('u-samira', 'Samira'), memberRow('u-dropbear', 'dropbear'), memberRow('u-gracie', 'gracie', 'Gracie Abernathy')];

/**
 * A channel row's action: its own button at compact and wide; on a phone, the row's "More" menu, then the item. The
 * second step passes at once when the first already opened a dialog.
 */
const rowAction = (button: string, row: string, item: string): DriverStep[] => [
  () => click('button', button)() !== false || click('button', `More for ${row}`)() !== false,
  () => document.querySelector('[role="dialog"]') !== null || click('[role="menuitem"]', item)() !== false,
];

/** The admin's own role, ranked (the presets read its position) and able to post. */
const POSTING = ['CREATE_MESSAGE', 'ATTACH_FILES', 'CREATE_REACTION'];

const channelStory = (section: 'channels' | 'private-channels', options: StoryOptions = {}) =>
  settingsStory(section, {
    ...options,
    handlers: [...(options.handlers ?? []), myRoles([...(options.actions ?? ADMIN), ...POSTING]), channelsHandler(ADMIN_CHANNELS), channelMembersHandler(PRIVATE_MEMBERS), ...permissionHandlers()],
  });

/** Channels, as a community admin: text and voice in position order, locks on the private ones, every row action. */
export const Channels = channelStory('channels');

/** Channels, light. */
export const ChannelsLight = channelStory('channels', { mode: 'light' });

/** Channels: many of them, and long names that cut before the row's buttons. */
export const ChannelsManyLongNames = channelStory('channels', { handlers: [channelsHandler(MANY_CHANNELS)] });

/** Channels with none (the server's list came back empty). */
export const ChannelsEmpty = channelStory('channels', { handlers: [channelsHandler([])] });

/** Channels while they load. */
export const ChannelsLoading = channelStory('channels', { handlers: [pending(CHANNELS_URL)] });

/** Channels that failed to load. */
export const ChannelsError = channelStory('channels', { handlers: [failing(CHANNELS_URL)] });

/** Someone who may create and edit channels but not delete them: no Delete on any row. */
export const ChannelsNoDelete = channelStory('channels', { actions: ['CREATE_CHANNEL', 'UPDATE_CHANNEL'] });

/** Someone who may only create channels: the list has no row actions. */
export const ChannelsCreateOnly = channelStory('channels', { actions: ['CREATE_CHANNEL'] });

/** A phone row's "More" menu (wider, the row's own buttons). */
export const ChannelsRowMenu = channelStory('channels', { clicks: () => [click('button', 'More for #clips')] });

/** Delete a channel: the question. */
export const ChannelDelete = channelStory('channels', { clicks: () => rowAction('Delete #clips', '#clips', 'Delete channel') });

/** Create channel: name, Text or Voice, and Private. */
export const ChannelCreate = channelStory('channels', { clicks: () => [click('button', 'Create channel')] });

/** Create channel with no name: what it says. */
export const ChannelCreateInvalid = channelStory('channels', {
  clicks: () => [click('button', 'Create channel'), wait(300), click('[role="dialog"] button', 'Create channel')],
});

/** Create channel with a name already taken: the server's 409. */
export const ChannelCreateTaken = channelStory('channels', {
  handlers: [http.post('/api/channels', () => HttpResponse.json({ statusCode: 409, message: 'Channel with this name already exists' }, { status: 409 }))],
  clicks: () => [
    click('button', 'Create channel'),
    wait(300),
    () => {
      const field = Array.from(document.querySelectorAll<HTMLInputElement>('[role="dialog"] input')).find(
        (input) => input.type !== 'radio' && input.type !== 'checkbox',
      );
      if (!field) return false;
      const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')?.set;
      setter?.call(field, 'clips');
      field.dispatchEvent(new Event('input', { bubbles: true }));
      return true;
    },
    wait(200),
    click('[role="dialog"] button', 'Create channel'),
  ],
});

/** The channel editor, General: the name; Permissions and Webhooks tabs for a manager. */
export const ChannelEdit = channelStory('channels', { clicks: () => [...rowAction('Edit #general', '#general', 'Edit channel')] });

/** The editor's Permissions: Private and the presets (Normal stored). */
export const ChannelEditPermissions = channelStory('channels', {
  clicks: () => [...rowAction('Edit #general', '#general', 'Edit channel'), wait(300), click('[role="tab"]', 'Permissions')],
});

/** The editor's Permissions on a read-only channel: the roles that can post, Admin kept automatically. */
export const ChannelEditReadOnly = settingsStory('channels', {
  actions: ADMIN,
  handlers: [channelsHandler(ADMIN_CHANNELS), myRoles([...ADMIN, ...POSTING]), ...permissionHandlers(READ_ONLY_OVERWRITES)],
  clicks: () => [...rowAction('Edit #general', '#general', 'Edit channel'), wait(300), click('[role="tab"]', 'Permissions')],
});

/** The editor's Permissions on a channel no preset makes: Custom, with what the overwrites say. */
export const ChannelEditCustom = settingsStory('channels', {
  handlers: [channelsHandler(ADMIN_CHANNELS), myRoles([...ADMIN, ...POSTING]), ...permissionHandlers(CUSTOM_OVERWRITES)],
  clicks: () => [...rowAction('Edit #general', '#general', 'Edit channel'), wait(300), click('[role="tab"]', 'Permissions')],
});

/** The editor's Webhooks: the channel's webhooks and Create. */
export const ChannelEditWebhooks = channelStory('channels', {
  clicks: () => [...rowAction('Edit #general', '#general', 'Edit channel'), wait(300), click('[role="tab"]', 'Webhooks')],
});

/** The editor for someone who may not manage permissions or webhooks: General alone, no tabs. */
export const ChannelEditNameOnly = settingsStory('channels', {
  actions: ['CREATE_CHANNEL', 'UPDATE_CHANNEL'],
  handlers: [channelsHandler(ADMIN_CHANNELS)],
  clicks: () => [...rowAction('Edit #general', '#general', 'Edit channel')],
});

/** Private channels: the first private channel's members, Remove on each, Add members. */
export const PrivateChannels = channelStory('private-channels');

/** Private channels, light. */
export const PrivateChannelsLight = channelStory('private-channels', { mode: 'light' });

/** Private channels with none yet. */
export const PrivateChannelsEmpty = channelStory('private-channels', { handlers: [channelsHandler(ADMIN_CHANNELS.map((c) => ({ ...c, isPrivate: false })))] });

/** A private channel with nobody in it. */
export const PrivateChannelsNoMembers = channelStory('private-channels', { handlers: [channelMembersHandler([])] });

/** A private channel's members while they load. */
export const PrivateChannelsLoading = channelStory('private-channels', { handlers: [pending('/api/channel-membership/channel/:channelId')] });

/** Someone who may manage channels but not channel members: no Remove, no Add members. */
export const PrivateChannelsReadOnly = channelStory('private-channels', { actions: ['CREATE_CHANNEL'] });

/** Members with long names. */
export const PrivateChannelsLongNames = channelStory('private-channels', {
  handlers: [
    channelMembersHandler([
      memberRow('u-long', 'maximilian_the_extraordinarily_long_username', 'Maximilian Alexander von Extraordinarily-Long'),
      ...PRIVATE_MEMBERS,
    ]),
  ],
});

/** Add members: the community's members not in the channel yet, searchable, pick several. */
export const PrivateChannelsAdd = channelStory('private-channels', { clicks: () => [click('button', 'Add members')] });

/** Remove someone: the question. */
export const PrivateChannelsRemove = channelStory('private-channels', { clicks: () => [click('button', 'Remove Samira')] });
