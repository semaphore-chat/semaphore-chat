/**
 * A person's profile by address (`/profile/:userId`, shell/lounge/screens/ProfileScreen.tsx, #848 C5): the real route
 * through the app's shell, at every width. The profile's friend states and roles are the Sheet's (`profile-sheet--*`);
 * here are the screen's own states.
 */
import { delay, http, HttpResponse } from 'msw';
import { avatarFileId, bannerFileId } from '../fixtures/avatars';
import { channelVoiceState } from '../fixtures/edge/voice';
import { defineScreen } from '../fixtures/screenStory';
import { bigCommunityScenario } from '../fixtures/scenarios';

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

const show = (id: string, answer: () => Response | Promise<Response>, voiceState?: ReturnType<typeof channelVoiceState>) =>
  defineScreen(bigCommunityScenario, `/profile/${id}?design=lounge`, {
    voiceState,
    extraHandlers: [
      http.get(`/api/users/${id}`, answer),
      http.get('/api/presence/user/:id', ({ params }) => HttpResponse.json({ userId: params.id, isOnline: true, status: 'online' })),
      http.get('/api/friends/status/:id', () => HttpResponse.json({ status: null, direction: null, friendshipId: null })),
    ],
  });

const aiko = () =>
  HttpResponse.json(
    person('u-aiko', {
      username: 'aiko',
      displayName: 'Aiko Tanaka',
      avatarUrl: avatarFileId('u-aiko', 'Aiko Tanaka'),
      bannerUrl: bannerFileId('u-aiko'),
      status: 'Mixing the new single 🎧',
      bio: 'Bass, synths and too many cables.\nAsk me about modular.',
    }),
  );

export const Loaded = show('u-aiko', aiko);

/** In a call: the call bar stays under the screen, at every width. */
export const InCall = show('u-aiko', aiko, channelVoiceState({ id: 'vc-squad', name: 'Squad Up', communityId: 'community-1' }, {}));

/** A long name, handle, status and bio: they wrap, and the column scrolls. */
export const LongContent = show('u-long', () =>
  HttpResponse.json(
    person('u-long', {
      username: 'a_handle_that_goes_on_for_quite_a_while_indeed',
      displayName: 'Maximilian Alexander-Featherstonehaugh the Third of Somewhere',
      status: 'Touring through the spring: Berlin, Prague, Vienna, Budapest, Kraków, Warsaw, Vilnius, Riga, Tallinn and Helsinki. Say hi!',
      bio: Array.from({ length: 8 }, (_, i) => `Paragraph ${i + 1}: a line about music, gear and the road, long enough to wrap.`).join('\n'),
    }),
  ),
);

export const Loading = show('u-slow', async () => {
  await delay('infinite');
  return HttpResponse.json({});
});

export const NotFound = show('u-gone', () => HttpResponse.json({ statusCode: 404, message: 'User not found' }, { status: 404 }));

export const LoadFailed = show('u-broken', () => HttpResponse.json({ statusCode: 500, message: 'Server error' }, { status: 500 }));
