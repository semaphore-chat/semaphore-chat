import { delay, http, HttpResponse } from 'msw';
import { defineScreen } from '../fixtures/screenStory';
import { buildScenario } from '../fixtures/builder';
import { bigCommunityScenario, primaryCommunity } from '../fixtures/scenarios';

/** Community settings / edit page. */
export const CommunitySettings = defineScreen(bigCommunityScenario, `/community/${primaryCommunity.id}/edit`);

// The Members tab, small enough that Add New Members is near the top.
const fewMembers = buildScenario({ seed: 'few-members', userCount: 3, meOverrides: { role: 'OWNER' } });
const membersPath = `/community/${fewMembers.communities[0].id}/edit?tab=members`;

/** Members: the instance owner's empty search lists people, those already here marked. */
export const CommunityMembers = defineScreen(fewMembers, membersPath);

/** Members, as a community admin before typing: the server lists nobody for an empty search. */
export const CommunityMembersAddPrompt = defineScreen(fewMembers, membersPath, {
  extraHandlers: [http.get('/api/users/search', () => HttpResponse.json([]))],
});

/** Members while the search for people to add runs. */
export const CommunityMembersAddLoading = defineScreen(fewMembers, membersPath, {
  extraHandlers: [
    http.get('/api/users/search', async () => {
      await delay('infinite');
      return HttpResponse.json([]);
    }),
  ],
});

/** Members when the search for people to add fails. */
export const CommunityMembersAddError = defineScreen(fewMembers, membersPath, {
  extraHandlers: [http.get('/api/users/search', () => HttpResponse.json({ message: 'Server error' }, { status: 500 }))],
});
