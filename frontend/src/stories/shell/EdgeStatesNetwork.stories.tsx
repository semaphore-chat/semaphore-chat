/**
 * The worst case for the app's chrome on a real screen: long names, heavy unread, a call, the socket reconnecting,
 * the browser offline and an install offer, all at once. See `fixtures/edge/states.ts` for how each is driven.
 */
import { edgeScreen } from '../fixtures/edge/states';
import { withLongNames, withUnread } from '../fixtures/modifiers';
import { bigCommunityScenario, primaryCommunity, generalChannel, secondChannel, firstDmGroup } from '../fixtures/scenarios';

const worst = withUnread(withUnread(withLongNames(bigCommunityScenario), secondChannel.id, 140, 12), firstDmGroup.id, 99, 3);

/** #general, mid-call. No update toast: `voiceActions` defers it for the whole call. */
export const WorstCaseInCall = edgeScreen(worst, `/community/${primaryCommunity.id}/channel/${generalChannel.id}`, {
  voice: true,
  isSocketConnected: false,
  offline: true,
  installPrompt: true,
});
