import { delay, http, HttpResponse } from 'msw';
import { defineScreen } from '../fixtures/screenStory';
import { buildScenario } from '../fixtures/builder';
import { defineComponent } from '../fixtures/componentStory';
import MemberManagement from '../../components/Community/MemberManagement';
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

// A short, a long and a very long name, with and without a display name.
const longNames = [
  { username: 'sofia_singh91', displayName: 'Sofia Singh' },
  { username: 'bartholomew_featherstonehaugh_of_the_release_team_2024', displayName: 'Bartholomew Maximilian Featherstonehaugh-Worthington III' },
  { username: 'omar_moreau21', displayName: null },
];
const longNameMembers = http.get('/api/membership/community/:communityId', () =>
  HttpResponse.json({
    members: fewMembers.membershipsByCommunity[fewMembers.communities[0].id].map((member, i) => ({
      ...member,
      user: { ...member.user, ...longNames[i % longNames.length] },
    })),
  }),
);

/** Members with long names: the name is cut short and both row buttons stay in the card. */
export const CommunityMembersLongNames = defineScreen(fewMembers, membersPath, {
  extraHandlers: [longNameMembers],
});

/** The same in the column a 320px phone leaves the card (the screenshot tools have no 320px viewport). */
export const CommunityMembersNarrowest = defineComponent(
  fewMembers,
  () => (
    <div style={{ width: 320, padding: '0 16px', boxSizing: 'border-box' }}>
      <MemberManagement communityId={fewMembers.communities[0].id} />
    </div>
  ),
  { maxWidth: false, extraHandlers: [longNameMembers] },
);
CommunityMembersNarrowest.meta = { viewports: ['phone'] };

/** The Roles tab: the header buttons wrap on phones and the table scrolls inside its card. */
export const CommunityRoles = defineScreen(fewMembers, `/community/${fewMembers.communities[0].id}/edit?tab=roles`);
