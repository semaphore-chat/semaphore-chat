/**
 * The Lounge's not-found page (the old router's `*`): the real route through the app's shell, at every width.
 * `?design=lounge` turns the new design on for the story. Signed out, `AuthGate` still answers first (the auth
 * screens are outside this choice).
 */
import { edgeScreen } from '../fixtures/edge/states';
import { defineScreen } from '../fixtures/screenStory';
import { bigCommunityScenario } from '../fixtures/scenarios';

const PATH = '/no/such/page?design=lounge';

export const Page = defineScreen(bigCommunityScenario, PATH);

export const PageLight = edgeScreen(bigCommunityScenario, PATH, {
  theme: { mode: 'light', accentColor: 'purple', intensity: 'balanced' },
});
