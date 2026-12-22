/**
 * The inbox of a new user (no conversations, no community; shell/lounge/pieces/inbox/firstStep.tsx): the real route.
 * The first step is in the centre at compact and wide, and in the list on a phone, which shows only the list.
 */
import { http, HttpResponse } from 'msw';
import { edgeScreen } from '../fixtures/edge/states';
import { defineScreen } from '../fixtures/screenStory';
import { emptyUserScenario } from '../fixtures/scenarios';

const PATH = '/direct-messages?design=lounge';

const rolesWith = (actions: string[]) =>
  http.get('/api/roles/my/instance', () =>
    HttpResponse.json({
      userId: emptyUserScenario.me.id,
      resourceId: null,
      resourceType: 'INSTANCE',
      roles: [{ id: 'role-new', name: 'Member', actions }],
    }),
  );

/** May create a community. */
export const CanCreate = defineScreen(emptyUserScenario, PATH, { extraHandlers: [rolesWith(['CREATE_COMMUNITY'])] });

export const CanCreateLight = edgeScreen(emptyUserScenario, PATH, {
  extraHandlers: [rolesWith(['CREATE_COMMUNITY'])],
  theme: { mode: 'light', accentColor: 'purple', intensity: 'balanced' },
});

/** May not: ask an admin, or join with an invite. */
export const CannotCreate = defineScreen(emptyUserScenario, PATH, { extraHandlers: [rolesWith([])] });
