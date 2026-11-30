/**
 * The new shell's profile Sheet (shell/lounge/pieces/profile/ProfileSheet.tsx, #848 C4 U2), open over the chat
 * template on its real data hooks: a centred panel at tablet and desktop width, a bottom sheet on a phone. Someone
 * else's profile with each friend state, your own (Edit profile), no pictures, long text, loading, not found and a
 * failed load. The 1:1 conversation's right island draws the same view (`dm-conversation--*`).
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

const handlers = (friend: Friend): HttpHandler[] => [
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
  http.get('/api/presence/user/:id', ({ params }) => HttpResponse.json({ userId: params.id, isOnline: params.id !== 'u-plain' })),
  http.get('/api/friends/status/:id', () => HttpResponse.json(FRIENDSHIP[friend])),
];

interface Options {
  mode?: ModeName;
  friend?: Friend;
}

const profileStory = (userId: string, { mode = 'dark', friend = 'none' }: Options = {}) =>
  defineComponent(
    bigCommunityScenario,
    (): JSX.Element => (
      <LoungePiecesFrame mode={mode} dock={() => <SampleDock />}>
        <ProfileSheet open userId={userId} onClose={() => undefined} />
      </LoungePiecesFrame>
    ),
    { maxWidth: false, extraHandlers: handlers(friend) },
  );

/** Someone else's profile: banner, avatar with presence, status, "About me", Message and Add friend. */
export const Other = profileStory('u-aiko');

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
