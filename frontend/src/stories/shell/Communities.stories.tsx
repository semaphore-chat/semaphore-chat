/**
 * The communities list (`/communities`): the real Lounge route, the user's communities and the discoverable ones, with
 * create and join-with-an-invite. The sandbox's owner is an instance OWNER, so Discover shows as well.
 *
 * Every state, dark and light: the list, empty, loading, a failed list and the join dialog. The whole page is one
 * centred column at every width.
 */
import { delay, http, HttpResponse } from 'msw';
import { ClickOnMount } from '../fixtures/interactions';
import { edgeScreen } from '../fixtures/edge/states';
import { defineScreen } from '../fixtures/screenStory';
import { bigCommunityScenario, emptyUserScenario } from '../fixtures/scenarios';

const PATH = '/communities?design=lounge';
const LIGHT = { mode: 'light' as const, accentColor: 'purple' as const, intensity: 'balanced' as const };

/** Every community on the server, plus one the user has not joined (an instance admin may see it). */
const discover = http.get('/api/community', () =>
  HttpResponse.json([
    ...bigCommunityScenario.communities.map(({ channels: _channels, memberIds: _memberIds, ownerId: _ownerId, ...rest }) => rest),
    {
      id: 'community-arcade',
      name: 'The Arcade',
      description: 'A place for high scores and late nights.',
      avatar: null,
      banner: null,
      createdAt: '2026-01-01T00:00:00.000Z',
    },
  ]),
);
const minePending = http.get('/api/community/mine', async () => {
  await delay('infinite');
  return HttpResponse.json([]);
});
const mineFailed = http.get('/api/community/mine', () =>
  HttpResponse.json({ statusCode: 500, message: 'Server error' }, { status: 500 }),
);

export const List = defineScreen(bigCommunityScenario, PATH, { extraHandlers: [discover] });

export const ListLight = edgeScreen(bigCommunityScenario, PATH, { extraHandlers: [discover], theme: LIGHT });

/** In a call: the call bar under the screen; the column above it scrolls, nothing is covered. */
export const InCallLight = edgeScreen(bigCommunityScenario, PATH, {
  extraHandlers: [discover],
  theme: LIGHT,
  voice: true,
});

/** A brand-new user in no community. */
export const Empty = defineScreen(emptyUserScenario, PATH);

export const EmptyLight = edgeScreen(emptyUserScenario, PATH, { theme: LIGHT });

/** Still loading the list: rows of skeletons. */
export const Loading = defineScreen(bigCommunityScenario, PATH, { extraHandlers: [discover, minePending] });

export const LoadingLight = edgeScreen(bigCommunityScenario, PATH, { extraHandlers: [discover, minePending], theme: LIGHT });

/** The list failed: the error and Try again. */
export const Error = defineScreen(bigCommunityScenario, PATH, { extraHandlers: [discover, mineFailed] });

export const ErrorLight = edgeScreen(bigCommunityScenario, PATH, { extraHandlers: [discover, mineFailed], theme: LIGHT });

const findJoin = () =>
  [...document.querySelectorAll<HTMLButtonElement>('button')].find((button) => button.textContent?.trim() === 'Join with an invite') ?? null;

/** The join dialog, opened from the page's own button. */
export const JoinDialog = defineScreen(bigCommunityScenario, PATH, {
  extraHandlers: [discover],
  overlay: <ClickOnMount find={findJoin} />,
});

export const JoinDialogLight = edgeScreen(bigCommunityScenario, PATH, {
  extraHandlers: [discover],
  theme: LIGHT,
  overlay: <ClickOnMount find={findJoin} />,
});
