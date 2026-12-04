/**
 * Message search in a channel (`/community/:communityId/channel/:channelId/search`): the real Lounge route through the
 * app's shell, on the sandbox's 40-message #general. `?design=lounge` turns the new design on for the story.
 *
 * Every state, dark and light: results with the match marked, the whole community's results, no results, loading and
 * a failed search. The story is captured at phone (the full-screen search), tablet and desktop (the centre island
 * beside the community).
 */
import { delay, http, HttpResponse } from 'msw';
import { edgeScreen } from '../fixtures/edge/states';
import { defineScreen } from '../fixtures/screenStory';
import { bigCommunityScenario, generalChannel, primaryCommunity } from '../fixtures/scenarios';

const SEARCH = `/community/${primaryCommunity.id}/channel/${generalChannel.id}/search`;
const loungePath = (query: string, scope?: 'community') =>
  `${SEARCH}?q=${encodeURIComponent(query)}${scope === 'community' ? '&scope=community' : ''}&design=lounge`;
const LIGHT = { mode: 'light' as const, accentColor: 'purple' as const, intensity: 'balanced' as const };

const searchPending = http.get('/api/messages/search/channel/:channelId', async () => {
  await delay('infinite');
  return HttpResponse.json([]);
});
const searchFailed = http.get('/api/messages/search/channel/:channelId', () =>
  HttpResponse.json({ statusCode: 500, message: 'Server error' }, { status: 500 }),
);

/** The matching messages of #general, newest first, with the match marked. */
export const Results = defineScreen(bigCommunityScenario, loungePath('fix'));

/** The same in light. */
export const ResultsLight = edgeScreen(bigCommunityScenario, loungePath('fix'), { theme: LIGHT });

/** Every channel in the community: the rows carry the channel's name too. */
export const AllChannels = defineScreen(bigCommunityScenario, loungePath('fix', 'community'));

export const AllChannelsLight = edgeScreen(bigCommunityScenario, loungePath('fix', 'community'), { theme: LIGHT });

/** Nothing matches the words: the way to widen the search. */
export const NoResults = defineScreen(bigCommunityScenario, loungePath('zzzz-no-match'));

export const NoResultsLight = edgeScreen(bigCommunityScenario, loungePath('zzzz-no-match'), { theme: LIGHT });

/** The query is on its way: the searching status and row skeletons. */
export const Loading = defineScreen(bigCommunityScenario, loungePath('fix'), { extraHandlers: [searchPending] });

export const LoadingLight = edgeScreen(bigCommunityScenario, loungePath('fix'), {
  theme: LIGHT,
  extraHandlers: [searchPending],
});

/** The search failed: the error and Try again, never "No messages found". */
export const Error = defineScreen(bigCommunityScenario, loungePath('fix'), { extraHandlers: [searchFailed] });

export const ErrorLight = edgeScreen(bigCommunityScenario, loungePath('fix'), {
  theme: LIGHT,
  extraHandlers: [searchFailed],
});
