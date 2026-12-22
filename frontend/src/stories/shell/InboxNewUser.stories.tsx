/**
 * The inbox of a new user (no conversations, no community; shell/lounge/pieces/inbox/firstStep.tsx): the real route.
 * The first step is in the centre at compact and wide, and in the list on a phone, which shows only the list.
 */
import { http, HttpResponse } from 'msw';
import { edgeScreen } from '../fixtures/edge/states';
import { defineScreen } from '../fixtures/screenStory';
import { emptyUserScenario } from '../fixtures/scenarios';

const PATH = '/direct-messages?design=lounge';

/** May create a community. */
export const CanCreate = defineScreen(emptyUserScenario, PATH);

export const CanCreateLight = edgeScreen(emptyUserScenario, PATH, {
  theme: { mode: 'light', accentColor: 'purple', intensity: 'balanced' },
});

/** May not: ask an admin, or join with an invite. */
export const CannotCreate = defineScreen(emptyUserScenario, PATH, {
  extraHandlers: [
    http.get('/api/roles/my/instance', () =>
      HttpResponse.json({ userId: emptyUserScenario.me.id, resourceId: null, resourceType: 'INSTANCE', roles: [] }),
    ),
  ],
});
