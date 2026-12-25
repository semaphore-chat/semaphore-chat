/**
 * The profile Sheet (shell/lounge/pieces/profile/ProfileSheet.tsx, #848 C4 U2), open over the chat
 * template on its real data hooks: a centred panel at tablet and desktop width, a bottom sheet on a phone. Someone
 * else's profile with each friend state, your own (Edit profile), no pictures, long text, loading, not found and a
 * failed load; opened in a community, their roles and "Member since" (several, many, only the default role). The 1:1 conversation's right island draws the same view (`dm-conversation--*`).
 */
import type { JSX } from 'react';
import { delay, http, HttpResponse, type HttpHandler } from 'msw';
import { ProfileSheet } from '../../shell/lounge/pieces/profile/ProfileSheet';
import type { ModeName } from '../../theme/derive/derivePalette';
import { avatarFileId, bannerFileId } from '../fixtures/avatars';
import { defineComponent } from '../fixtures/componentStory';
import { LoungePiecesFrame } from '../fixtures/LoungePiecesFrame';
import { SampleDock } from '../fixtures/layoutSamples';
import { bigCommunityScenario } from '../fixtures/scenarios';

const me = bigCommunityScenario.me;
const COMMUNITY = bigCommunityScenario.communities[0]!.id;

const person = (id: string, fields: Record<string, unknown>) => ({
  id,
  role: 'USER',
  lastSeen: null,
  displayName: null,
  avatarUrl: null,
  bannerUrl: null,
  bio: null,
  status: null,
  ...fields,
});

const PEOPLE: Record<string, ReturnType<typeof person>> = {
  'u-aiko': person('u-aiko', {
    username: 'aiko',
    displayName: 'Aiko Tanaka',
    avatarUrl: avatarFileId('u-aiko', 'Aiko Tanaka'),
    bannerUrl: bannerFileId('u-aiko'),
    status: 'Mixing the new single 🎧',
    bio: 'Bass, synths and too many cables.\nAsk me about modular.',
  }),
  'u-plain': person('u-plain', { username: 'dropbear' }),
  'u-slow-member': person('u-slow-member', { username: 'slowpoke', displayName: 'Sol Park' }),
  'u-roles': person('u-roles', { username: 'kwame', displayName: 'Kwame Mensah', status: 'Running the Friday game night' }),
  'u-long': person('u-long', {
    username: 'a_handle_that_goes_on_for_quite_a_while_indeed',
    displayName: 'Maximilian Alexander-Featherstonehaugh the Third of Somewhere',
    avatarUrl: avatarFileId('u-long', 'Maximilian'),
    status: 'Touring through the spring: Berlin, Prague, Vienna, Budapest, Kraków, Warsaw, Vilnius, Riga, Tallinn and Helsinki. Say hi!',
    bio: Array.from({ length: 10 }, (_, i) => `Paragraph ${i + 1}: a line about music, gear and the road, long enough to wrap.`).join('\n').slice(0, 500),
  }),
};

type Friend = 'none' | 'sent' | 'received' | 'friends';
const FRIENDSHIP: Record<Friend, Record<string, unknown>> = {
  none: { status: null, direction: null, friendshipId: null },
  sent: { status: 'PENDING', direction: 'sent', friendshipId: 'f-1' },
  received: { status: 'PENDING', direction: 'received', friendshipId: 'f-1' },
  friends: { status: 'ACCEPTED', direction: null, friendshipId: 'f-1' },
};

/** Coloured roles: the pill has a dot in the colour. */
const ROLE_COLOURS: Record<string, string> = { Admin: '#ff8fb8', Design: '#e0c060', 'Community Admin': '#ff8fb8', 'Event Hosts': '#000080' };

const role = (name: string, position: number, isDefault = false) => ({
  id: `r-${name}`,
  name,
  position,
  isDefault,
  colour: ROLE_COLOURS[name] ?? null,
  hoist: true,
  actions: [],
  createdAt: '2025-01-01T00:00:00.000Z',
});

/** Each person's roles in the community, in the server's order; the default Member role is never shown. */
const ROLES: Record<string, ReturnType<typeof role>[]> = {
  'u-aiko': [role('Member', 100, true), role('Event Hosts', 12), role('Admin', 1), role('Design', 6)],
  'u-plain': [role('Member', 100, true)],
  'u-roles': [
    role('Member', 100, true),
    role('Community Admin', 2, true),
    role('Moderator', 3, true),
    role('Design', 6),
    role('Event Hosts', 12),
    role('Voice Regulars', 14),
    role('Beta Testers', 15),
    role('Translators', 16),
    role('Night Owls', 17),
    role('Community Events Coordinator And Then Some And Then Even More Words', 20),
  ],
};

const publicClip = (i: number) => ({
  id: `clip-${i}`,
  fileId: `file-${i}`,
  channelId: null,
  durationSeconds: 45 * i,
  isPublic: true,
  capturedAt: '2026-03-05T15:30:00Z',
  downloadUrl: `/file/file-${i}`,
  sizeBytes: 18_000_000 * i,
  filename: `replay-${i}.mp4`,
});

const handlers = (friend: Friend): HttpHandler[] => [
  http.get('/api/livekit/clips/user/:userId', ({ params }) =>
    HttpResponse.json(params.userId === 'u-aiko' ? [publicClip(1), publicClip(2)] : []),
  ),
  // Their member entry never answers: the skeleton stays (the profile has loaded).
  http.get('/api/membership/community/:communityId/user/u-slow-member', async () => {
    await delay('infinite');
    return HttpResponse.json({});
  }),
  http.get('/api/membership/community/:communityId/user/:userId', ({ params }) => {
    const roles = ROLES[String(params.userId)];
    if (!roles) return HttpResponse.json({ statusCode: 404, message: 'Membership not found' }, { status: 404 });
    return HttpResponse.json({
      id: `m-${String(params.userId)}`,
      userId: params.userId,
      communityId: params.communityId,
      joinedAt: '2025-03-14T12:00:00.000Z',
      roles,
    });
  }),
  http.get('/api/users/u-slow', async () => {
    await delay('infinite');
    return HttpResponse.json({});
  }),
  http.get('/api/users/u-gone', () => HttpResponse.json({ statusCode: 404, message: 'User not found' }, { status: 404 })),
  http.get('/api/users/u-broken', () => HttpResponse.json({ statusCode: 500, message: 'Server error' }, { status: 500 })),
  http.get('/api/users/:id', ({ params }) => {
    const found = PEOPLE[String(params.id)];
    return found ? HttpResponse.json(found) : undefined;
  }),
  http.get('/api/presence/user/:id', ({ params }) => HttpResponse.json({ userId: params.id, isOnline: params.id !== 'u-plain', status: params.id === 'u-plain' ? 'offline' : 'online' })),
  http.get('/api/friends/status/:id', () => HttpResponse.json(FRIENDSHIP[friend])),
];

/** Everyone is online and idle (listed before the default presence handler: the first match wins). */
const idlePresence = http.get('/api/presence/user/:id', ({ params }) =>
  HttpResponse.json({ userId: params.id, isOnline: true, status: 'idle' }),
);

interface Options {
  mode?: ModeName;
  friend?: Friend;
  /** Opened inside this community: their roles and "Member since". */
  communityId?: string;
  /** They are online but idle: the away dot. */
  idle?: boolean;
}

const profileStory = (userId: string, { mode = 'dark', friend = 'none', communityId, idle = false }: Options = {}) =>
  defineComponent(
    bigCommunityScenario,
    (): JSX.Element => (
      <LoungePiecesFrame mode={mode} dock={() => <SampleDock />}>
        <ProfileSheet open userId={userId} communityId={communityId ?? null} onClose={() => undefined} />
      </LoungePiecesFrame>
    ),
    { maxWidth: false, extraHandlers: [...(idle ? [idlePresence] : []), ...handlers(friend)] },
  );

/** Someone else's profile: banner, avatar with presence, status, "About me", Message and Add friend. */
export const Other = profileStory('u-aiko');

/** They are idle: the avatar has the away dot. */
export const OtherIdle = profileStory('u-aiko', { idle: true });

/** The same, light. */
export const OtherLight = profileStory('u-aiko', { mode: 'light' });

/** Your request waits for them: Cancel friend request. */
export const FriendRequestSent = profileStory('u-aiko', { friend: 'sent' });

/** Their request waits for you: Accept friend request. */
export const FriendRequestReceived = profileStory('u-aiko', { friend: 'received' });

/** Already friends: a Friends pill. */
export const Friends = profileStory('u-aiko', { friend: 'friends' });

/** Your own profile: Edit profile, no Message or friend button. */
export const Own = profileStory(me.id);

/** Your own, light. */
export const OwnLight = profileStory(me.id, { mode: 'light' });

/** No avatar, banner, status or bio: initials on their colour, the banner in their colour, offline. */
export const NoPictures = profileStory('u-plain');

/** A long name, handle, status and a 500-character bio: they wrap, and the Sheet scrolls. */
export const LongContent = profileStory('u-long');

/** Loading. */
export const Loading = profileStory('u-slow');

/** The account does not exist (404). */
export const NotFound = profileStory('u-gone');

/** The profile could not be loaded: Try again. */
export const LoadFailed = profileStory('u-broken');

/** Opened in a community: "Member since" and their roles, highest first (never the default Member role). */
export const InCommunity = profileStory('u-aiko', { communityId: COMMUNITY });

/** The same, light. */
export const InCommunityLight = profileStory('u-aiko', { mode: 'light', communityId: COMMUNITY });

/** Many roles, one far too long: they wrap, and the long one cuts with an ellipsis. */
export const ManyRoles = profileStory('u-roles', { communityId: COMMUNITY });

/** Only the default Member role: "Member since" and no "Roles". */
export const OnlyDefaultRole = profileStory('u-plain', { communityId: COMMUNITY });

/** Their profile has loaded but their member entry hasn't: the skeleton stays, so nothing jumps when it lands. */
export const SlowMember = profileStory('u-slow-member', { communityId: COMMUNITY });
