/**
 * A community's settings (`/community/:communityId/settings`, `.../settings/:section`;
 * shell/lounge/screens/CommunitySettingsScreen.tsx) in the real Lounge frame (#848 C4, U3a): Overview and Invites on the
 * template with their loading, error, empty and long states, the dialogs (create and delete an invite,
 * delete the community), the nav for each kind of manager, and create community (`/community/create`). Part 2: Channels
 * (the list, its row actions per permission, create, delete and the channel editor's General, Permissions and Webhooks
 * tabs) and Private channels (members, remove, the add-members sheet). Part 3: Roles and Members. Part 4 (M2): Custom
 * emoji, Soundboard, Mention groups and Moderation.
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
import { oidcSettings } from '../fixtures/oidcSettings';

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
  'READ_ROLE',
  'READ_MEMBER',
  'KICK_USER',
  'BAN_USER',
  'UPDATE_MEMBER',
  'DELETE_MEMBER',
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

const CUSTOM_LINK = '/api/invite/custom/:communityId';
const customLink = (name: string | null, uses = 0, allowsSignUp = false) =>
  http.get(CUSTOM_LINK, () => HttpResponse.json({ communityId: LOUNGE_COMMUNITY_ID, name, uses, allowsSignUp }));
const LONG_LINK = 'saturday-morning-cartoon-society';
const customLinkRefused = (method: 'put' | 'delete', status: number, errorCode?: string) =>
  http[method](CUSTOM_LINK, () => HttpResponse.json({ statusCode: status, errorCode, message: 'Refused' }, { status }));

/** A link the story's own save or turn off changes, so the card read again shows what was done. */
const changingCustomLink = (start: string | null, uses: number): HttpHandler[] => {
  let link = { communityId: LOUNGE_COMMUNITY_ID, name: start, uses, allowsSignUp: false };
  return [
    http.get(CUSTOM_LINK, () => HttpResponse.json(link)),
    http.put(CUSTOM_LINK, async ({ request }) => {
      link = { ...link, name: ((await request.json()) as { name: string }).name };
      return HttpResponse.json(link);
    }),
    http.delete(CUSTOM_LINK, () => {
      link = { ...link, name: null, uses: 0 };
      return new HttpResponse(null, { status: 204 });
    }),
  ];
};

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

/** Types into the field with this placeholder (a search field hides its label visually). */
const fill = (placeholder: string, text: string): DriverStep => () => {
  const field = Array.from(document.querySelectorAll<HTMLInputElement>('input')).find((input) => input.placeholder === placeholder);
  if (!field) return false;
  const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')?.set;
  setter?.call(field, text);
  field.dispatchEvent(new Event('input', { bubbles: true }));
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
          ? ({ route: listRoute, params: { communityId: LOUNGE_COMMUNITY_ID } } as const)
          : ({ route: sectionRoute, params: { communityId: LOUNGE_COMMUNITY_ID, section } } as const);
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
        customLink(null),
        ...loungeCommunityHandlers,
      ],
      ...(inCall ? { voiceState: inCallState } : {}),
    },
  );

const createStory = ({ mode = 'dark', handlers = [], clicks }: StoryOptions = {}) =>
  defineComponent(
    bigCommunityScenario,
    () => (
      <Frame mode={mode} choice={{ route: createRoute, params: {} }}>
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

/** The custom link on: the full link, how many joined, copy, change and turn off (an invite-only server). */
const linkStory = (options: StoryOptions = {}) =>
  settingsStory('invites', { ...options, handlers: [...(options.handlers ?? []), customLink('couch-co-op', 14)] });

export const CustomLink = linkStory();
export const CustomLinkLight = linkStory({ mode: 'light' });
/** An open server's note: new people can join through it too. */
export const CustomLinkOpenServer = settingsStory('invites', {
  handlers: [oidcSettings({ registrationMode: 'OPEN', provider: false }), customLink('couch-co-op', 14, true)],
});
export const CustomLinkWithProvider = linkStory({ handlers: [oidcSettings()] });
export const CustomLinkClosedServer = linkStory({ handlers: [oidcSettings({ registrationMode: 'CLOSED', provider: false })] });
/** The longest name: the link wraps. */
export const CustomLinkLongName = settingsStory('invites', { handlers: [customLink(LONG_LINK, 1204)] });
export const CustomLinkNobodyJoined = settingsStory('invites', { handlers: [customLink('couch-co-op', 0)] });
export const CustomLinkOneJoined = settingsStory('invites', { handlers: [customLink('couch-co-op', 1)] });
/** Someone who may only invite: the link and Copy link alone. */
export const CustomLinkInviteOnlyRole = settingsStory('invites', { actions: ['CREATE_INVITE'], handlers: [customLink('couch-co-op', 14)] });
/** Off, for someone who may only invite: no card. */
export const CustomLinkOffInviteOnlyRole = settingsStory('invites', { actions: ['CREATE_INVITE'] });
export const CustomLinkLoading = settingsStory('invites', { handlers: [pending(CUSTOM_LINK)] });
export const CustomLinkError = settingsStory('invites', { handlers: [failing(CUSTOM_LINK)] });

const setSteps = (name: string): DriverStep[] => [click('button', 'Set a custom link'), fill('our-name', name)];
const saveSteps = (name: string): DriverStep[] => [...setSteps(name), wait(100), click('[role="dialog"] button', 'Save link')];
const setStory = (steps: DriverStep[], handlers: HttpHandler[] = []) => settingsStory('invites', { handlers, clicks: () => steps });

/** Set a custom link, the field empty: the example link, Save link off. */
export const CustomLinkSet = setStory([click('button', 'Set a custom link')]);
export const CustomLinkSetTyped = setStory(setSteps('Couch-Co-Op'));
export const CustomLinkSetLongName = setStory(setSteps(LONG_LINK));
export const CustomLinkSetTooShort = setStory(saveSteps('ab'));
export const CustomLinkSetTooLong = setStory(saveSteps(`${LONG_LINK}x`));
export const CustomLinkSetCharacters = setStory(saveSteps('our name'));
export const CustomLinkSetHyphens = setStory(saveSteps('our--name'));
export const CustomLinkSetTaken = setStory(saveSteps('gaming'), [customLinkRefused('put', 409, 'CUSTOM_LINK_TAKEN')]);
export const CustomLinkSetFailed = setStory(saveSteps('gaming'), [customLinkRefused('put', 500)]);
export const CustomLinkSetSaving = setStory(saveSteps('gaming'), [
  http.put(CUSTOM_LINK, async () => {
    await delay('infinite');
    return HttpResponse.json({});
  }),
]);
export const CustomLinkSaved = setStory(saveSteps('gaming'), changingCustomLink(null, 0));
/** Change: the warning about the old name, Save link off until it changes. */
export const CustomLinkChange = linkStory({ clicks: () => [click('button', 'Change')] });
export const CustomLinkTurnOff = linkStory({ clicks: () => [click('button', 'Turn off')] });
const turnOffSteps = (): DriverStep[] => [click('button', 'Turn off'), wait(100), click('[role="dialog"] button', 'Turn off link')];
export const CustomLinkTurnOffFailed = linkStory({ handlers: [customLinkRefused('delete', 500)], clicks: turnOffSteps });
export const CustomLinkTurnedOff = settingsStory('invites', { handlers: changingCustomLink('couch-co-op', 14), clicks: turnOffSteps });

/** Delete community: the name typed to confirm. */
export const DeleteCommunity = settingsStory('overview', { clicks: () => [click('nav button', 'Delete community')] });

/** Delete community on a long name: the question and the line to type wrap. */
export const DeleteCommunityLongName = settingsStory('overview', {
  handlers: [communityHandler({ name: 'The Extremely Long-Named Saturday Morning Cartoon Appreciation Society and Snack Bar' })],
  clicks: () => [click('nav button', 'Delete community')],
});

/** Someone who may only invite: the Invites section alone, no Delete community. */
export const InvitesOnly = settingsStory(null, { actions: ['CREATE_INVITE'] });

/** Someone who may manage roles and emoji only: those rows show; Overview is not theirs. */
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
  () => <Frame mode="dark" choice={{ route: createRoute, params: {} }} />,
  { maxWidth: false, extraHandlers: [instanceRoles([]), ...loungeCommunityHandlers] },
);

// ---------------------------------------------------------------------------------------------------------------
// Part 2: Channels and Private channels

const CHANNELS_URL = `/api/channels/community/${LOUNGE_COMMUNITY_ID}`;
const adminChannel = (id: string, name: string, type: 'TEXT' | 'VOICE', position: number, isPrivate = false, preset = 'NORMAL', slowmodeSeconds = 0) => ({
  id,
  name,
  communityId: LOUNGE_COMMUNITY_ID,
  type,
  isPrivate,
  createdAt: AT,
  position,
  slowmodeSeconds,
  voiceBitrateKbps: null as number | null,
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
/** What the server accepts in an overwrite. */
const OVERRIDABLE = [
  'READ_CHANNEL', 'CREATE_MESSAGE', 'ATTACH_FILES', 'CREATE_REACTION', 'PIN_MESSAGE', 'UNPIN_MESSAGE', 'DELETE_ANY_MESSAGE',
  'JOIN_CHANNEL', 'SPEAK', 'VIDEO', 'SCREEN_SHARE', 'MUTE_PARTICIPANT', 'CAPTURE_REPLAY',
];
const permissionHandlers = (overwrites: unknown[] = [], { roles: storyRoles = STORY_ROLES, preset = 'NORMAL' } = {}): HttpHandler[] => [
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
  http.get(`/api/roles/community/${LOUNGE_COMMUNITY_ID}`, () => HttpResponse.json({ communityId: LOUNGE_COMMUNITY_ID, roles: storyRoles })),
  http.get('/api/channels/:id/overwrites', ({ params }) => HttpResponse.json({ channelId: params.id, preset, overwrites, overridableActions: OVERRIDABLE, keptOnListCount: 212 }),
  ),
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

const slowmodeChannels = (seconds: number) =>
  channelsHandler(ADMIN_CHANNELS.map((channel) => (channel.id === 'ch-general' ? { ...channel, slowmodeSeconds: seconds } : channel)));
const editGeneral = (): DriverStep[] => [...rowAction('Edit #general', '#general', 'Edit channel')];

/** The editor's Slow mode off. */
export const ChannelEditSlowmodeOff = channelStory('channels', { handlers: [slowmodeChannels(0)], clicks: editGeneral });

/** The editor's Slow mode set to a preset (1 minute). */
export const ChannelEditSlowmodeOn = channelStory('channels', { handlers: [slowmodeChannels(60)], clicks: editGeneral });

/** The editor with a slow mode another client set that is not in the list (45 seconds): shown as it is. */
export const ChannelEditSlowmodeUnlisted = channelStory('channels', { handlers: [slowmodeChannels(45)], clicks: editGeneral });

const voiceBitrate = (kbps: number | null) =>
  channelsHandler(ADMIN_CHANNELS.map((channel) => (channel.id === 'vc-squad' ? { ...channel, voiceBitrateKbps: kbps } : channel)));
const editVoice = (): DriverStep[] => [...rowAction('Edit Squad Up', 'Squad Up', 'Edit channel')];

/** A voice channel's editor with no bitrate of its own. */
export const ChannelEditBitrateDefault = channelStory('channels', { handlers: [voiceBitrate(null)], clicks: editVoice });

/** A voice channel set to 64 kbps: what it costs each listener. */
export const ChannelEditBitrateSet = channelStory('channels', { handlers: [voiceBitrate(64)], clicks: editVoice });

/** The highest bitrate: the longest words, with what browsers really send. */
export const ChannelEditBitrateHighest = channelStory('channels', { handlers: [voiceBitrate(384)], clicks: editVoice });

/** A bitrate another client stored that is not in the list: shown as it is. */
export const ChannelEditBitrateUnlisted = channelStory('channels', { handlers: [voiceBitrate(72)], clicks: editVoice });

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

// Who may see and do what (#1306): the roles that can see a private channel, and the advanced permissions.

/** Clicks the first element of `selector` whose text has `part` in it. */
const clickPart = (selector: string, part: string): DriverStep => () => {
  const element = Array.from(document.querySelectorAll<HTMLElement>(selector)).find((candidate) => candidate.textContent?.includes(part));
  if (!element) return false;
  element.click();
  return true;
};

/** Picks a target in the advanced permissions (the select opens on mouse down). */
const pickTarget = (name: string): DriverStep[] => [
  () => {
    const box = document.querySelector('[role="dialog"] [role="combobox"]');
    if (!box) return false;
    box.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, button: 0 }));
    return true;
  },
  clickPart('[role="option"]', name),
  wait(300),
];

const openPermissions = (row = '#general'): DriverStep[] => [...rowAction(`Edit ${row}`, row, 'Edit channel'), wait(300), click('[role="tab"]', 'Permissions'), wait(300)];
const openAdvanced = (target?: string, row?: string): DriverStep[] => [
  ...openPermissions(row),
  clickPart('button', 'Advanced permissions'),
  wait(300),
  ...(target ? pickTarget(target) : []),
];

interface AccessStory {
  overwrites?: unknown[];
  roles?: typeof STORY_ROLES;
  preset?: string;
  /** The signed-in user's role: below Admin, so Admin is above them. */
  as?: { position: number; actions: string[] };
  handlers?: HttpHandler[];
  clicks: () => DriverStep[];
}

const accessStory = ({ overwrites = [], roles: storyRoles = STORY_ROLES, preset, as, handlers = [], clicks }: AccessStory) =>
  settingsStory('channels', {
    handlers: [
      ...handlers,
      channelsHandler(ADMIN_CHANNELS),
      as
        ? http.get('/api/roles/my/community/:communityId', () =>
            HttpResponse.json({
              resourceType: 'COMMUNITY',
              userId: me.id,
              resourceId: LOUNGE_COMMUNITY_ID,
              roles: [{ id: 'r-host', name: 'Event host', isDefault: false, createdAt: AT, ...as }],
            }),
          )
        : myRoles([...ADMIN, ...OVERRIDABLE]),
      channelMembersHandler(PRIVATE_MEMBERS),
      ...permissionHandlers(overwrites, { roles: storyRoles, preset }),
    ],
    clicks,
  });

const MIXED_OVERWRITES = [
  { targetType: 'EVERYONE', roleId: null, allow: [], deny: ['CREATE_MESSAGE'] },
  { targetType: 'ROLE', roleId: 'r-host', allow: ['CREATE_MESSAGE', 'PIN_MESSAGE', 'READ_SOUNDBOARD_SOUND'], deny: ['ATTACH_FILES', 'CREATE_REACTION'] },
];
const MODS_SEE = [{ targetType: 'ROLE', roleId: 'r-mod', allow: ['READ_CHANNEL'], deny: [] }];
const ACCESS_LONG_ROLES = [
  ...STORY_ROLES,
  { id: 'r-long', name: 'The people who keep the Friday tournament running and also water the plants', position: 20, isDefault: false, createdAt: AT, actions: ['CREATE_MESSAGE'] },
  { id: 'r-unbroken', name: 'Averyveryveryveryveryveryveryveryveryveryveryveryverylongrolename', position: 21, isDefault: false, createdAt: AT, actions: [] },
];
const ACCESS_MANY_ROLES = [
  ...STORY_ROLES,
  ...Array.from({ length: 46 }, (_, i) => ({ id: `r-n${i}`, name: `Squad ${i + 1}`, position: 11 + i, isDefault: false, createdAt: AT, actions: ['CREATE_MESSAGE'] })),
];

/** A private channel opened to Moderator: the roles that can see it, and who that is in words. */
export const ChannelEditPrivateRoles = accessStory({ overwrites: MODS_SEE, clicks: () => openPermissions('#mod-room') });

/** Turning Private on and choosing a role: what the save will do, the history included. */
export const ChannelEditPrivateRolesUnsaved = accessStory({
  clicks: () => [...openPermissions(), clickPart('label', 'Private channel'), wait(300), clickPart('label', 'Moderator')],
});

/** Turning Private off says that everyone will see it, old messages included. */
export const ChannelEditMadePublic = accessStory({ clicks: () => [...openPermissions('#mod-room'), clickPart('label', 'Private channel')] });

/** Advanced permissions for @everyone: no View row. */
export const ChannelAdvancedEveryone = accessStory({ overwrites: MIXED_OVERWRITES, clicks: () => openAdvanced() });

/** Advanced permissions for a role with allows, denies, inherits and a setting the screen doesn't list. */
export const ChannelAdvancedMixed = accessStory({ overwrites: MIXED_OVERWRITES, clicks: () => openAdvanced('Event host') });

/** A voice channel: the voice group too. */
export const ChannelAdvancedVoice = accessStory({ overwrites: CUSTOM_OVERWRITES, clicks: () => openAdvanced('Event host', 'Squad Up') });

/** A role denied View: who will still see the channel. */
export const ChannelAdvancedDeniedView = accessStory({
  overwrites: [{ targetType: 'ROLE', roleId: 'r-host', allow: [], deny: ['READ_CHANNEL'] }],
  clicks: () => openAdvanced('Event host'),
});

/** A role above the user's: Deny blocked, and actions the user lacks disabled, each with why. */
export const ChannelAdvancedDisabledByRank = accessStory({
  // Everything a community admin does here, but no pinning
  as: { position: 10, actions: [...ADMIN, ...POSTING, 'READ_CHANNEL'] },
  clicks: () => openAdvanced('Admin'),
});

/** Picks a state of one action in the advanced permissions. */
const choose = (action: string, state: string): DriverStep => () => {
  const group = Array.from(document.querySelectorAll('[role="radiogroup"]')).find(
    (candidate) => document.getElementById(candidate.getAttribute('aria-labelledby') ?? '')?.textContent === action,
  );
  const radio = group?.querySelector<HTMLElement>(`[role="radio"][aria-label="${state}"]`);
  if (!radio) return false;
  radio.click();
  return true;
};

/** Denying a lower role what people above also hold through it: the warning, and the offer to allow it for them. */
export const ChannelAdvancedDenyTakesFromAbove = accessStory({
  as: { position: 10, actions: [...ADMIN, ...POSTING, 'READ_CHANNEL'] },
  clicks: () => [...openAdvanced('Member'), choose('Send messages', 'Deny')],
});

const showKept: DriverStep = () => {
  const note = Array.from(document.querySelectorAll('[role="dialog"] span')).find((el) => el.textContent?.startsWith('Kept for '));
  note?.scrollIntoView({ block: 'center' });
  return !!note;
};

/** Denying @everyone what roles at or above the user's hold: who is allowed it, so the save doesn't take it from them. */
const keptStory = (position: number) =>
  accessStory({
    as: { position, actions: [...ADMIN, ...POSTING, 'READ_CHANNEL'] },
    clicks: () => [...openAdvanced(), choose('Send messages', 'Deny'), wait(300), showKept],
  });

export const ChannelAdvancedKeptOneRole = keptStory(5);
export const ChannelAdvancedKeptRoles = keptStory(10);

/** A role allowed only part of what Read-only takes: Custom, so its allow is kept. */
export const ChannelEditPartialAllow = accessStory({
  preset: 'READ_ONLY',
  overwrites: [
    { targetType: 'EVERYONE', roleId: null, allow: [], deny: POSTING },
    { targetType: 'ROLE', roleId: 'r-host', allow: ['CREATE_REACTION'], deny: [] },
  ],
  clicks: () => openPermissions(),
});

/** A save on its way. */
export const ChannelEditSaving = accessStory({
  handlers: [http.put('/api/channels/:id/overwrites', async () => { await delay('infinite'); return HttpResponse.json({}); })],
  clicks: () => [...openPermissions(), clickPart('label', 'Announcement'), wait(200), clickPart('[role="dialog"] button', 'Save changes')],
});

/** Long role names in the roles that can see a private channel. */
export const ChannelEditLongRoleNames = accessStory({ overwrites: MODS_SEE, roles: ACCESS_LONG_ROLES, clicks: () => openPermissions('#mod-room') });

/** Fifty roles, on a phone. */
export const ChannelEditManyRoles = accessStory({ overwrites: MODS_SEE, roles: ACCESS_MANY_ROLES, clicks: () => openPermissions('#mod-room') });
ChannelEditManyRoles.meta = { viewports: ['phone'] };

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

/** The channel's permissions changed under the editor: the draft stays, and it says what is saved now. */
function channelConflictStory(theirs: unknown[] | 'same', roles = STORY_ROLES) {
  // The first load is Normal; after the refused save the stored set is `theirs` ('same': what the save sent).
  let moved = false;
  let sent: { preset: string; overwrites: unknown[] } | null = null;
  return channelStory('channels', {
    handlers: [
      http.get(`/api/roles/community/${LOUNGE_COMMUNITY_ID}`, () => HttpResponse.json({ communityId: LOUNGE_COMMUNITY_ID, roles })),
      http.get('/api/channels/:id/overwrites', ({ params }) =>
        HttpResponse.json({
          channelId: params.id,
          ...(!moved ? { preset: 'NORMAL', overwrites: [] } : theirs === 'same' ? sent : { preset: 'CUSTOM', overwrites: theirs }),
          revision: moved ? 'r2' : 'r1',
        }),
      ),
      http.put('/api/channels/:id/overwrites', async ({ request }) => {
        sent = (await request.json()) as typeof sent;
        moved = true;
        return HttpResponse.json({ statusCode: 409, message: 'Changed' }, { status: 409 });
      }),
    ],
    clicks: () => [
      ...rowAction('Edit #general', '#general', 'Edit channel'),
      wait(300),
      click('[role="tab"]', 'Permissions'),
      () => {
        const option = Array.from(document.querySelectorAll<HTMLElement>('[role="dialog"] label')).find((label) => label.textContent?.startsWith('Read-only'));
        option?.click();
        return option !== undefined;
      },
      wait(200),
      click('[role="dialog"] button', 'Save changes'),
    ],
  });
}
export const ChannelEditConflict = channelConflictStory(CUSTOM_OVERWRITES);

/** Someone else saved the very thing this user picked: nothing left to save. */
export const ChannelEditConflictNothingLeft = channelConflictStory('same');

const LONG_ROLES = Array.from({ length: 9 }, (_, i) => ({
  ...STORY_ROLES[0],
  id: `r-long-${i}`,
  name: `Release coordination and announcements team ${i + 1}`,
  position: 200 + i,
}));
/** A long stored set on a phone: the message is in view after the refused save. */
export const ChannelEditConflictLongSet = channelConflictStory(
  LONG_ROLES.map((role) => ({ targetType: 'ROLE', roleId: role.id, allow: ['CREATE_MESSAGE'], deny: ['ATTACH_FILES', 'CREATE_REACTION'] })),
  [...STORY_ROLES, ...LONG_ROLES],
);
ChannelEditConflictLongSet.meta = { viewports: ['phone'] };

/** A stored entry names a role the list does not have yet: Save is off, and says why. */
export const ChannelEditRoleLoading = channelStory('channels', {
  handlers: [
    http.get('/api/channels/:id/overwrites', ({ params }) =>
      HttpResponse.json({
        channelId: params.id,
        preset: 'CUSTOM',
        overwrites: [{ targetType: 'ROLE', roleId: 'r-new', allow: [], deny: ['CREATE_REACTION'] }],
        revision: 'r1',
      }),
    ),
  ],
  clicks: () => [
    ...rowAction('Edit #general', '#general', 'Edit channel'),
    wait(300),
    click('[role="tab"]', 'Permissions'),
    () => {
      const option = Array.from(document.querySelectorAll<HTMLElement>('[role="dialog"] label')).find((label) => label.textContent?.startsWith('Read-only'));
      option?.click();
      return option !== undefined;
    },
  ],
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

// ---------------------------------------------------------------------------------------------------------------
// Part 3: Roles and Members

const ROLES_URL = `/api/roles/community/${LOUNGE_COMMUNITY_ID}`;
const MEMBERS_URL = `/api/membership/community/${LOUNGE_COMMUNITY_ID}`;
const AT_ROLES = '2026-01-01T00:00:00.000Z';

const storyRole = (id: string, name: string, position: number, isDefault: boolean, actions: string[], colour: string | null = null, hoist = false) => ({
  colour,
  hoist,
  id,
  name,
  position,
  isDefault,
  createdAt: AT_ROLES,
  actions,
});
const STORY_PEOPLE_ROLES = [
  storyRole('r-admin', 'Community Admin', 1, true, ADMIN, null, true),
  storyRole('r-mod', 'Moderator', 5, true, ['CREATE_MESSAGE', 'CREATE_REACTION', 'KICK_USER', 'TIMEOUT_USER', 'MANAGE_CHANNEL_PERMISSIONS'], '#5ed1d1', true),
  storyRole('r-host', 'Event host', 10, false, ['CREATE_MESSAGE', 'CREATE_REACTION'], '#c792f0'),
  storyRole('r-member', 'Member', 100, true, ['CREATE_MESSAGE', 'READ_MESSAGE', 'CREATE_REACTION']),
];
const MANY_ROLES = [
  storyRole('r-long', 'Senior Release Coordination and Announcements Team for the Desktop App', 1, false, ADMIN),
  ...Array.from({ length: 18 }, (_, i) => storyRole(`r-${i}`, `Team ${i + 1}`, i * 5 + 5, false, ['CREATE_MESSAGE'])),
  ...STORY_PEOPLE_ROLES.slice(0, 3),
  STORY_PEOPLE_ROLES[3],
];

const rolesHandler = (list: unknown[] = STORY_PEOPLE_ROLES) => http.get(ROLES_URL, () => HttpResponse.json({ communityId: LOUNGE_COMMUNITY_ID, roles: list }));
const ROLE_HOLDERS: Record<string, ReturnType<typeof person>[]> = {
  'r-admin': [person(me.id, me.username)],
  'r-mod': [person('u-samira', 'samira', 'Samira'), person('u-dropbear', 'dropbear')],
  'r-host': [person('u-gracie', 'gracie', 'Gracie Abernathy')],
  'r-member': [person(me.id, me.username), person('u-samira', 'samira', 'Samira'), person('u-dropbear', 'dropbear'), person('u-gracie', 'gracie', 'Gracie Abernathy')],
};
const roleHoldersHandler = (holders: Record<string, ReturnType<typeof person>[]> = ROLE_HOLDERS) =>
  http.get(`${ROLES_URL}/:roleId/users`, ({ params }) =>
    HttpResponse.json((holders[String(params.roleId)] ?? []).map((person) => ({ userId: person.id, username: person.username, displayName: person.displayName }))),
  );

const roleMember = (user: ReturnType<typeof person>, roleIds: string[]) => ({
  id: `m-${user.id}`,
  userId: user.id,
  communityId: LOUNGE_COMMUNITY_ID,
  joinedAt: AT_ROLES,
  user: { ...user, avatarUrl: null, bannerUrl: null, lastSeen: null, bio: null, status: null, role: 'USER' },
  roles: STORY_PEOPLE_ROLES.filter((role) => roleIds.includes(role.id)),
});
const membersHandler = (list: unknown[]) => http.get(MEMBERS_URL, () => HttpResponse.json({ members: list }));
/** The four people the role counts and the role editor's people agree on. */
const rolesMembersHandler = () =>
  membersHandler([
    roleMember(person(me.id, me.username), ['r-admin', 'r-member']),
    roleMember(person('u-samira', 'samira', 'Samira'), ['r-mod', 'r-member']),
    roleMember(person('u-dropbear', 'dropbear'), ['r-mod', 'r-member']),
    roleMember(person('u-gracie', 'gracie', 'Gracie Abernathy'), ['r-host', 'r-member']),
  ]);
const MEMBER_ROLE_IDS: Record<string, string[]> = {
  [me.id]: ['r-admin', 'r-member'],
  'u-samira': ['r-admin', 'r-member'],
  'u-dropbear': ['r-mod', 'r-member'],
  'u-gracie': ['r-mod', 'r-member'],
};
const roleOfMemberHandler = (roleIdsByUser: Record<string, string[]> = MEMBER_ROLE_IDS) =>
  http.get(`/api/roles/user/:userId/community/${LOUNGE_COMMUNITY_ID}`, ({ params }) =>
    HttpResponse.json({
      userId: params.userId,
      resourceId: LOUNGE_COMMUNITY_ID,
      resourceType: 'COMMUNITY',
      roles: STORY_PEOPLE_ROLES.filter((role) => (roleIdsByUser[String(params.userId)] ?? ['r-member']).includes(role.id)),
    }),
  );
const accountsHandler = (list: unknown[]) => http.get('/api/users/search', () => HttpResponse.json(list));
const account = (id: string, username: string, displayName: string | null = null) => ({
  id,
  username,
  displayName,
  avatarUrl: null,
  bannerUrl: null,
  lastSeen: null,
  bio: null,
  status: null,
  role: 'USER',
});
const NEW_ACCOUNTS = [
  account('u-newbie', 'newbie', 'Sam Newman'),
  account('u-nightowl', 'nightowl', 'The Night Owl'),
  account('u-jo', 'jo', 'Jo'),
];

/** A role row's Edit/Delete: its own button at compact and wide; on a phone, its More menu (the first step passes at once once open). */
const roleRowAction = (row: string, item: string): DriverStep[] => [
  () => click('button', `Edit ${row}`)() !== false || click('button', `More for ${row}`)() !== false,
  () => document.querySelector('[role="dialog"]') !== null || click('[role="menuitem"]', item)() !== false,
];

const rolesStory = (options: StoryOptions = {}) =>
  settingsStory('roles', {
    ...options,
    handlers: [...(options.handlers ?? []), rolesMembersHandler(), rolesHandler(), roleHoldersHandler()],
  });

/** What a member's More menu asks before offering kick, time out and ban (`useMemberModeration`). */
const moderationTargetHandlers = [
  http.get(`/api/membership/community/${LOUNGE_COMMUNITY_ID}/user/:userId`, ({ params }) =>
    HttpResponse.json(
      roleMember(person(String(params.userId), String(params.userId).replace('u-', '')), MEMBER_ROLE_IDS[String(params.userId)] ?? ['r-member']),
    ),
  ),
  // Another person's account only: `/users/profile` is your own and stays with the scenario's handler.
  http.get('/api/users/:userId', ({ params }) =>
    params.userId === 'profile' ? undefined : HttpResponse.json(account(String(params.userId), String(params.userId).replace('u-', ''))),
  ),
  http.get('/api/moderation/timeout-status/:communityId/:userId', ({ params }) =>
    HttpResponse.json({ isTimedOut: params.userId === 'u-gracie' }),
  ),
  // The list decides whether a row you don't outrank has anything to offer.
  http.get('/api/moderation/timeouts/:communityId', () => HttpResponse.json([{ id: 't-gracie', userId: 'u-gracie' }])),
];

const membersStory = (options: StoryOptions = {}) =>
  settingsStory('members', {
    ...options,
    handlers: [...(options.handlers ?? []), roleOfMemberHandler(), accountsHandler(NEW_ACCOUNTS), ...moderationTargetHandlers],
  });

/** A row's own action, or its phone menu's item: the second step passes once a dialog is open. */
const roleButton = (button: string, row: string, item: string): DriverStep[] => [
  () => click('button', button)() !== false || click('button', `More for ${row}`)() !== false,
  () => document.querySelector('[role="dialog"]') !== null || click('[role="menuitem"]', item)() !== false,
];

/** Roles, as a community admin: the defaults and a custom role, in rank order, with member counts and Default tags. */
export const Roles = rolesStory();

/** Roles, light. */
export const RolesLight = rolesStory({ mode: 'light' });

/** Roles: many of them, and long names that cut before the row's controls. */
export const RolesManyLongNames = rolesStory({ handlers: [rolesHandler(MANY_ROLES), roleHoldersHandler()] });

/** Roles with none (the server's list came back empty). */
export const RolesEmpty = rolesStory({ handlers: [rolesHandler([])] });

/** Roles while they load. */
export const RolesLoading = rolesStory({ handlers: [pending(ROLES_URL)] });

/** Roles that failed to load. */
export const RolesError = rolesStory({ handlers: [failing(ROLES_URL)] });

/** Create role: the name field and every permission as a switch row, grouped. */
export const RoleCreate = rolesStory({ clicks: () => [click('button', 'Create role')] });

/** The role editor: Event host, its permissions and its people. */
export const RoleEditor = rolesStory({ clicks: () => [...roleRowAction('Event host', 'Edit role')] });

/** The role editor with the permissions searched: only what matches stays. */
export const RoleEditorSearch = rolesStory({
  clicks: () => [...roleRowAction('Event host', 'Edit role'), wait(300), fill('Search permissions', 'ban')],
});

/** The role editor searched to the soundboard's permissions: their names and what each allows. */
export const RoleEditorSoundboard = rolesStory({
  clicks: () => [...roleRowAction('Event host', 'Edit role'), wait(300), fill('Search permissions', 'soundboard')],
});

/** The role editor searched to the file permissions: only those the server has. */
export const RoleEditorFiles = rolesStory({
  clicks: () => [...roleRowAction('Event host', 'Edit role'), wait(300), fill('Search permissions', 'file')],
});

/** The role editor with the people searched, ready to add someone. */
export const RoleEditorMembers = rolesStory({
  clicks: () => [...roleRowAction('Event host', 'Edit role'), wait(300), fill('Search members to add', 'samira')],
});

/** The role editor, light: the colour, its preview on both themes and the grouping switch. */
export const RoleEditorLight = rolesStory({ mode: 'light', clicks: () => [...roleRowAction('Event host', 'Edit role')] });

/** A role with no colour that is shown separately. */
export const RoleEditorNoColour = rolesStory({ clicks: () => [...roleRowAction('Community Admin', 'Edit role')] });

/** A hex that is not a colour: the field says so and Save waits. */
export const RoleEditorInvalidHex = rolesStory({
  clicks: () => [...roleRowAction('Event host', 'Edit role'), wait(300), fill('#8e75ff', '#12')],
});

/** The default Member role has no colour or grouping. */
export const RoleEditorMemberRole = rolesStory({ clicks: () => [...roleRowAction('Member', 'Edit role')] });

/** Someone else changed the colour meanwhile: the user's choice stays, with what is saved now and "Use theirs". */
function colourConflictStory() {
  let moved = false;
  return rolesStory({
    handlers: [
      http.get(ROLES_URL, () =>
        HttpResponse.json({
          communityId: LOUNGE_COMMUNITY_ID,
          roles: STORY_PEOPLE_ROLES.map((role) => (moved && role.id === 'r-host' ? { ...role, colour: '#ffa366', hoist: true } : role)),
        }),
      ),
      http.put(`${ROLES_URL}/:roleId`, () => {
        moved = true;
        return HttpResponse.json({ statusCode: 409, message: 'The role changed, reload and try again' }, { status: 409 });
      }),
      roleHoldersHandler(),
    ],
    clicks: () => [
      ...roleRowAction('Event host', 'Edit role'),
      wait(300),
      () => {
        const swatch = document.querySelector<HTMLInputElement>('[role="dialog"] input[aria-label="Blue"]');
        swatch?.click();
        return swatch !== null;
      },
      click('[role="dialog"] button', 'Save changes'),
    ],
  });
}
export const RoleEditorColourConflict = colourConflictStory();

/** Someone who may edit roles but not read them: the list says so; Reset is still theirs. */
export const RolesNoRead = rolesStory({ actions: ['UPDATE_ROLE'] });

/** A member with nothing to manage sees no Roles row. */
export const RolesNoAccess = rolesStory({ actions: ['READ_MEMBER'] });

/** On a phone a role's controls are one More menu. */
export const RolesPhoneMenu = rolesStory({ clicks: () => [click('button', 'More for Event host')] });

/** A role saved while another admin changed it: the server kept both, and the toast says so. */
export const RoleSaveMerged = rolesStory({
  // What comes back differs from what was sent, as after a merge.
  handlers: [http.put(`${ROLES_URL}/:roleId`, () => HttpResponse.json({ id: 'r-host', name: 'Event host', position: 10, isDefault: false, createdAt: AT, actions: ['CREATE_MESSAGE'] }))],
  clicks: () => [...roleRowAction('Event host', 'Edit role'), wait(300), click('[role="dialog"] button', 'Save changes')],
});
RolesPhoneMenu.meta = { viewports: ['phone'] };

/** Delete a role: the question. */
export const RoleDelete = rolesStory({ clicks: () => [...roleButton('Delete Event host', 'Event host', 'Delete role')] });

/** Members: everyone with their picture, handle and role tags, each with a More menu. */
export const Members = membersStory();

/** Members, light. */
export const MembersLight = membersStory({ mode: 'light' });

/** Members with long names and long user names. */
export const MembersManyLongNames = membersStory({
  handlers: [
    membersHandler([
      roleMember(person('u-long', 'maximilian_the_extraordinarily_long_username', 'Maximilian Alexander von Extraordinarily-Long'), ['r-admin', 'r-mod', 'r-host', 'r-member']),
      ...['u-samira', 'u-dropbear', 'u-gracie'].map((id, i) => roleMember(person(id, id === 'u-samira' ? 'samira' : id === 'u-dropbear' ? 'dropbear' : 'gracie', id === 'u-gracie' ? 'Gracie Abernathy' : null), i === 0 ? ['r-admin', 'r-member'] : ['r-member'])),
    ]),
  ],
});

/** Members with none. */
export const MembersEmpty = membersStory({ handlers: [membersHandler([])] });

/** Members while they load. */
export const MembersLoading = membersStory({ handlers: [pending(MEMBERS_URL)] });

/** Members that failed to load. */
export const MembersError = membersStory({ handlers: [failing(MEMBERS_URL)] });

/** A member's More menu: change roles, remove, kick, time out, ban. */
export const MembersMenu = membersStory({ clicks: () => [click('button', 'More for Samira')] });

/** Someone who may only change roles: the menu has Change roles alone. */
export const MembersRolesOnly = membersStory({ actions: ['UPDATE_MEMBER'] });

/** Someone who may only add members: Add member, and no row menus. */
export const MembersAddOnly = membersStory({ actions: ['CREATE_MEMBER'] });

/** A member with nothing to manage sees no Members row. */
export const MembersNoAccess = membersStory({ actions: ['READ_MEMBER'] });

/** Change roles: one switch per role for Samira. */
export const MemberRoles = membersStory({ clicks: () => [click('button', 'More for Samira'), wait(200), click('[role="menuitem"]', 'Change roles')] });

/** Add member: the people not in the community yet that the search finds. */
export const MemberAdd = membersStory({ clicks: () => [click('button', 'Add member'), wait(300), fill('Search people', 'n')] });

/** Add member before anything is typed, as a community admin (the server lists nobody for an empty search). */
export const MemberAddPrompt = membersStory({ handlers: [accountsHandler([])], clicks: () => [click('button', 'Add member')] });

/** Add member: the search finds no one. */
export const MemberAddNoOne = membersStory({
  handlers: [accountsHandler([])],
  clicks: () => [click('button', 'Add member'), wait(300), fill('Search people', 'zzz')],
});

/** Add member while the search runs. */
export const MemberAddLoading = membersStory({ handlers: [pending('/api/users/search')], clicks: () => [click('button', 'Add member')] });

/** Add member: the search failed. */
export const MemberAddError = membersStory({ handlers: [failing('/api/users/search')], clicks: () => [click('button', 'Add member')] });

/** On a phone a member's More menu is the row's own control too. */
export const MembersPhoneMenu = membersStory({ clicks: () => [click('button', 'More for Samira')] });
MembersPhoneMenu.meta = { viewports: ['phone'] };

/** Remove someone, for who may not Kick (who may, removes by kicking): the question. */
export const MemberRemove = membersStory({
  actions: ADMIN.filter((action) => action !== 'KICK_USER'),
  clicks: () => [click('button', 'More for dropbear'), wait(200), click('[role="menuitem"]', 'Remove from community')],
});

/** Someone below you: Kick, Time out and Ban under the other actions. */
export const MembersModerationMenu = membersStory({ clicks: () => [click('button', 'More for dropbear')] });

/** Someone timed out: Remove timeout stands in for Time out. */
export const MembersTimedOutMenu = membersStory({ clicks: () => [click('button', 'More for Gracie Abernathy')] });

/** Only the timeout permission, and someone of your rank who is timed out: their row releases them. */
export const MembersReleaseOnlyMenu = membersStory({
  actions: ['TIMEOUT_USER'],
  handlers: [
    membersHandler([roleMember(person(me.id, 'alexk', 'Alex Kim'), ['r-admin', 'r-member']), roleMember(person('u-gracie', 'gracie', 'Gracie Abernathy'), ['r-admin', 'r-member'])]),
  ],
  clicks: () => [click('button', 'More for Gracie Abernathy')],
});

/** The dialog's own chunk loads on the first moderation action. */
const dialogShown: DriverStep = () => document.querySelector('[role="dialog"] textarea') !== null;

/** Ban someone: the reason and whether it ends. */
export const MemberBan = membersStory({ clicks: () => [click('button', 'More for dropbear'), wait(500), click('[role="menuitem"]', 'Ban'), dialogShown] });

// ---------------------------------------------------------------------------------------------------------------
// Part 4: Custom emoji, Soundboard, Mention groups and Moderation (M2)

const EMOJI_URL = `/api/custom-emoji/community/${LOUNGE_COMMUNITY_ID}`;
const SOUNDS_URL = `/api/soundboard/community/${LOUNGE_COMMUNITY_ID}`;
const GROUPS_URL = `/api/alias-groups/community/${LOUNGE_COMMUNITY_ID}`;
const BANS_URL = `/api/moderation/bans/${LOUNGE_COMMUNITY_ID}`;
const TIMEOUTS_URL = `/api/moderation/timeouts/${LOUNGE_COMMUNITY_ID}`;
const LOGS_URL = `/api/moderation/logs/${LOUNGE_COMMUNITY_ID}`;

/** The community admin plus what the last four sections need beyond it. */
const MODERATION = [...ADMIN, 'UNBAN_USER', 'VIEW_MODERATION_LOGS'];
const SOUNDBOARD = [...ADMIN, 'READ_SOUNDBOARD_SOUND'];
const MENTION_GROUPS = [...ADMIN, 'READ_ALIAS_GROUP'];
const ONLY_INVITES = ['CREATE_INVITE'];

const storyEmoji = (name: string, key: string) => ({
  id: `e-${key}`,
  communityId: LOUNGE_COMMUNITY_ID,
  name,
  fileId: avatarFileId(`emoji-${key}`, `:${name}:`),
  createdBy: me.id,
  createdAt: AT,
});
const STORY_EMOJI = [storyEmoji('party_blob', 'party'), storyEmoji('thumbsup', 'thumbs'), storyEmoji('couch', 'couch'), storyEmoji('gg', 'gg')];
const MANY_EMOJI = [
  storyEmoji('party_blob_extra_long_shortcode', 'long'),
  ...Array.from({ length: 18 }, (_, i) => storyEmoji(`emoji_${i + 1}`, `e-${i}`)),
  ...STORY_EMOJI,
];
const emojiHandler = (list: unknown[] = STORY_EMOJI) => http.get(EMOJI_URL, () => HttpResponse.json(list));

const storySound = (name: string, key: string, emoji: string | null = null) => ({
  id: `s-${key}`,
  communityId: LOUNGE_COMMUNITY_ID,
  name,
  emoji,
  fileId: avatarFileId(`sound-${key}`, key),
  createdBy: me.id,
  createdAt: AT,
});
const STORY_SOUNDS = [
  storySound('Air horn', 'horn', '📯'),
  storySound('Sad trombone', 'sad', '🎺'),
  storySound('Couch victory', 'win', '🏆'),
  storySound('Nice', 'nice', '👌'),
];
const MANY_SOUNDS = [
  storySound('The extremely long sound name that fills the row before its buttons', 'long', '📢'),
  ...Array.from({ length: 18 }, (_, i) => storySound(`Sound ${i + 1}`, `s-${i}`)),
  ...STORY_SOUNDS,
];
const soundsHandler = (list: unknown[] = STORY_SOUNDS) => http.get(SOUNDS_URL, () => HttpResponse.json(list));

const storyGroup = (id: string, name: string, memberCount: number) => ({ id, name, communityId: LOUNGE_COMMUNITY_ID, memberCount });
const STORY_GROUPS = [storyGroup('g-designers', 'designers', 2), storyGroup('g-mods', 'mods', 3), storyGroup('g-speedrun-crew', 'speedrun-crew', 1)];
const MANY_GROUPS = [
  storyGroup('g-long', 'the-group-with-a-name-that-is-exactly-fifty-characters', 2),
  ...Array.from({ length: 16 }, (_, i) => storyGroup(`g-${i}`, `team-${i + 1}`, i % 3)),
];
const groupsHandler = (list: unknown[] = STORY_GROUPS) => http.get(GROUPS_URL, () => HttpResponse.json(list));
const groupPerson = (id: string, username: string, displayName: string | null = null) => ({ id, username, displayName, avatarUrl: null });
const GROUP_PEOPLE: Record<string, ReturnType<typeof groupPerson>[]> = {
  'g-designers': [groupPerson('u-samira', 'samira', 'Samira'), groupPerson('u-gracie', 'gracie', 'Gracie Abernathy')],
  'g-mods': [groupPerson(me.id, me.username), groupPerson('u-samira', 'samira', 'Samira'), groupPerson('u-dropbear', 'dropbear')],
  'g-speedrun-crew': [groupPerson('u-dropbear', 'dropbear')],
};
const groupDetailHandler = (people: Record<string, ReturnType<typeof groupPerson>[]> = GROUP_PEOPLE) =>
  http.get('/api/alias-groups/:groupId', ({ params }) => {
    const id = String(params.groupId);
    const summary = STORY_GROUPS.find((entry) => entry.id === id) ?? storyGroup(id, id, 0);
    return HttpResponse.json({ ...summary, createdAt: AT, members: people[id] ?? [] });
  });

const moderationUser = (id: string, username: string, displayName: string | null = null) => ({
  ...person(id, username, displayName),
  avatarUrl: null,
  bannerUrl: null,
  lastSeen: null,
  bio: null,
  status: null,
  role: 'USER',
});
const MOD_PEOPLE = {
  samira: moderationUser('u-samira', 'samira', 'Samira'),
  dropbear: moderationUser('u-dropbear', 'dropbear'),
  gracie: moderationUser('u-gracie', 'gracie', 'Gracie Abernathy'),
  long: moderationUser('u-long', 'maximilian_the_extraordinarily_long_username', 'Maximilian Alexander von Extraordinarily-Long'),
};
const storyBan = (id: string, userKey: keyof typeof MOD_PEOPLE, overrides: Record<string, unknown> = {}) => ({
  id,
  communityId: LOUNGE_COMMUNITY_ID,
  userId: MOD_PEOPLE[userKey].id,
  moderatorId: me.id,
  reason: 'Spam',
  createdAt: AT,
  expiresAt: null,
  active: true,
  user: MOD_PEOPLE[userKey],
  moderator: moderationUser(me.id, me.username, me.displayName),
  ...overrides,
});
const STORY_BANS = [
  storyBan('b-1', 'samira'),
  storyBan('b-2', 'dropbear', { reason: null, createdAt: hoursFromNow(-48) }),
  storyBan('b-3', 'gracie', { reason: 'Ban evasion', expiresAt: hoursFromNow(72) }),
];
const storyTimeout = (id: string, userKey: keyof typeof MOD_PEOPLE, overrides: Record<string, unknown> = {}) => ({
  id,
  communityId: LOUNGE_COMMUNITY_ID,
  userId: MOD_PEOPLE[userKey].id,
  moderatorId: me.id,
  reason: 'Cooling off',
  createdAt: AT,
  expiresAt: new Date(Date.now() + 2 * 3_600_000).toISOString(),
  user: MOD_PEOPLE[userKey],
  moderator: moderationUser(me.id, me.username, me.displayName),
  ...overrides,
});
const STORY_TIMEOUTS = [storyTimeout('t-1', 'dropbear'), storyTimeout('t-2', 'long', { reason: 'Spoilers in general' })];
const storyLog = (id: string, action: string, userKey: keyof typeof MOD_PEOPLE | null, overrides: Record<string, unknown> = {}) => ({
  id,
  communityId: LOUNGE_COMMUNITY_ID,
  moderatorId: me.id,
  targetUserId: userKey ? MOD_PEOPLE[userKey].id : null,
  action,
  reason: 'Raiding',
  createdAt: AT,
  moderator: moderationUser(me.id, me.username, me.displayName),
  targetUser: userKey ? MOD_PEOPLE[userKey] : null,
  ...overrides,
});
const STORY_LOGS = [
  storyLog('l-1', 'BAN_USER', 'samira', { reason: 'Spam' }),
  storyLog('l-2', 'TIMEOUT_USER', 'dropbear', { reason: 'Cooling off' }),
  storyLog('l-3', 'KICK_USER', 'gracie', { reason: null }),
  storyLog('l-4', 'DELETE_MESSAGE', null, { reason: 'Spoilers', targetMessageId: 'm-1' }),
  storyLog('l-5', 'REMOVE_TIMEOUT', 'dropbear', { reason: 'Appeal accepted' }),
];
const moderationHandlers = (bans: unknown[] = STORY_BANS, timeouts: unknown[] = STORY_TIMEOUTS, logs: { action: string }[] = STORY_LOGS) => [
  http.get(BANS_URL, () => HttpResponse.json(bans)),
  http.get(TIMEOUTS_URL, () => HttpResponse.json(timeouts)),
  http.get(LOGS_URL, ({ request }) => {
    const action = new URL(request.url).searchParams.get('action');
    const matching = action ? logs.filter((entry) => entry.action === action) : logs;
    return HttpResponse.json({ logs: matching, total: matching.length });
  }),
];

const emojiStory = (options: StoryOptions = {}) => settingsStory('custom-emoji', { ...options, handlers: [...(options.handlers ?? []), emojiHandler()] });
const soundboardStory = (options: StoryOptions = {}) =>
  settingsStory('soundboard', { ...options, actions: options.actions ?? SOUNDBOARD, handlers: [...(options.handlers ?? []), soundsHandler()] });
const groupsStory = (options: StoryOptions = {}) =>
  settingsStory('mention-groups', {
    ...options,
    actions: options.actions ?? MENTION_GROUPS,
    handlers: [...(options.handlers ?? []), groupsHandler(), groupDetailHandler(), rolesMembersHandler()],
  });
const moderationStory = (options: StoryOptions = {}) =>
  settingsStory('moderation', { ...options, actions: options.actions ?? MODERATION, handlers: [...(options.handlers ?? []), ...moderationHandlers()] });

/** Custom emoji: the list with pictures and shortcodes and the upload form. */
export const CustomEmoji = emojiStory();

/** Custom emoji, light. */
export const CustomEmojiLight = emojiStory({ mode: 'light' });

/** Custom emoji: many, with a shortcode at the 32-character limit. */
export const CustomEmojiManyLongNames = emojiStory({ handlers: [emojiHandler(MANY_EMOJI)] });

/** Custom emoji with none. */
export const CustomEmojiEmpty = emojiStory({ handlers: [emojiHandler([])] });

/** Custom emoji while they load. */
export const CustomEmojiLoading = emojiStory({ handlers: [pending(EMOJI_URL)] });

/** Custom emoji that failed to load. */
export const CustomEmojiError = emojiStory({ handlers: [failing(EMOJI_URL)] });

/** Delete an emoji: the question. */
export const CustomEmojiDelete = emojiStory({ clicks: () => [click('button', 'Delete :party_blob:')] });

/** A member without MANAGE_EMOJIS does not see the section. */
export const CustomEmojiNoAccess = emojiStory({ actions: ONLY_INVITES });

/** Custom emoji on a phone: rows instead of the table. */
export const CustomEmojiPhone = emojiStory();
CustomEmojiPhone.meta = { viewports: ['phone'] };

/** Soundboard: the clips with their emoji, preview and delete. */
export const Soundboard = soundboardStory();

/** Soundboard, light. */
export const SoundboardLight = soundboardStory({ mode: 'light' });

/** Soundboard: many, with a name at the 50-character limit. */
export const SoundboardManyLongNames = soundboardStory({ handlers: [soundsHandler(MANY_SOUNDS)] });

/** Soundboard with none. */
export const SoundboardEmpty = soundboardStory({ handlers: [soundsHandler([])] });

/** Soundboard while it loads. */
export const SoundboardLoading = soundboardStory({ handlers: [pending(SOUNDS_URL)] });

/** Soundboard that failed to load. */
export const SoundboardError = soundboardStory({ handlers: [failing(SOUNDS_URL)] });

/** Add sound: the name, optional emoji and clip. */
export const SoundboardAdd = soundboardStory({ clicks: () => [click('button', 'Add sound')] });

/** Delete a sound: the question. */
export const SoundboardDelete = soundboardStory({ clicks: () => [click('button', 'Delete Air horn')] });

/** A member without a soundboard action does not see the section. */
export const SoundboardNoAccess = soundboardStory({ actions: ONLY_INVITES });

/** Soundboard on a phone: rows instead of the table. */
export const SoundboardPhone = soundboardStory();
SoundboardPhone.meta = { viewports: ['phone'] };

/** Mention groups: `@group` and its member count, with Edit and Delete. */
export const MentionGroups = groupsStory();

/** Mention groups, light. */
export const MentionGroupsLight = groupsStory({ mode: 'light' });

/** Mention groups: many, with a long name. */
export const MentionGroupsManyLongNames = groupsStory({ handlers: [groupsHandler(MANY_GROUPS)] });

/** Mention groups with none. */
export const MentionGroupsEmpty = groupsStory({ handlers: [groupsHandler([])] });

/** Mention groups while they load. */
export const MentionGroupsLoading = groupsStory({ handlers: [pending(GROUPS_URL)] });

/** Mention groups that failed to load. */
export const MentionGroupsError = groupsStory({ handlers: [failing(GROUPS_URL)] });

/** Create a group: its name and the searched member list. */
export const MentionGroupCreate = groupsStory({ clicks: () => [click('button', 'Create group')] });

/** Edit a group: its current members picked. */
export const MentionGroupEdit = groupsStory({ clicks: () => [click('button', 'Edit @designers')] });

/** Delete a group: the question. */
export const MentionGroupDelete = groupsStory({ clicks: () => [click('button', 'Delete @mods')] });

/** A member without a mention-group action does not see the section. */
export const MentionGroupsNoAccess = groupsStory({ actions: ONLY_INVITES });

/** Mention groups on a phone: rows instead of the table. */
export const MentionGroupsPhone = groupsStory();
MentionGroupsPhone.meta = { viewports: ['phone'] };

/** Moderation: the ban list, the active timeouts and the log in plain words. */
export const Moderation = moderationStory();

/** Moderation, light. */
export const ModerationLight = moderationStory({ mode: 'light' });

/** Moderation with many entries and a long name. */
export const ModerationManyLongNames = moderationStory({
  handlers: [
    ...moderationHandlers(
      [...STORY_BANS, storyBan('b-4', 'long', { reason: 'An extremely long reason that keeps going past the row it is meant for' })],
      [...STORY_TIMEOUTS, storyTimeout('t-3', 'gracie')],
      [...STORY_LOGS, storyLog('l-6', 'UNBAN_USER', 'gracie', { reason: 'Appeal accepted' })],
    ),
  ],
});

/** Moderation with nothing to show: nobody banned or timed out, an empty log. */
export const ModerationEmpty = moderationStory({ handlers: [...moderationHandlers([], [], [])] });

/** Moderation while it loads. */
export const ModerationLoading = moderationStory({ handlers: [pending(BANS_URL), pending(TIMEOUTS_URL), pending(LOGS_URL)] });

/** Moderation that failed to load. */
export const ModerationError = moderationStory({ handlers: [failing(BANS_URL), failing(TIMEOUTS_URL), failing(LOGS_URL)] });

/** Unban someone: the question with its optional reason. */
export const ModerationUnban = moderationStory({ clicks: () => [click('button', 'Unban')] });

/** A ban-list viewer without UNBAN_USER or VIEW_MODERATION_LOGS: the list alone. */
export const ModerationBansOnly = moderationStory({ actions: ['VIEW_BAN_LIST'] });

/** A member without a moderation action does not see the section. */
export const ModerationNoAccess = moderationStory({ actions: ONLY_INVITES });

/** Moderation on a phone: the rows and the log stack. */
export const ModerationPhone = moderationStory();
ModerationPhone.meta = { viewports: ['phone'] };

