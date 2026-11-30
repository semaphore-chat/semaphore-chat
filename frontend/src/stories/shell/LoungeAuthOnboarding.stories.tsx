/**
 * The Lounge's onboarding screen (shell/lounge/auth/OnboardingScreen.tsx) on the real kit:
 * every step, the field rules, a setup the server refuses, the setup token it explains, the
 * status still loading or failed, and the missing-token state. The step stories drive the
 * wizard as a person would, so what is shown is the screen's own answer.
 */
import { useEffect } from 'react';
import { http, HttpResponse, type HttpHandler } from 'msw';
import type { OnboardingStatusDto } from '../../api-client/types.gen';
import { OnboardingScreen } from '../../shell/lounge/auth/OnboardingScreen';
import type { ModeName } from '../../theme/derive/derivePalette';
import type { LadleStoryComponent } from '../fixtures/screenStory';
import { PublicShell } from '../fixtures/PublicShell';
import { KitFrameStage } from '../fixtures/kitStory';
import { makeHandlers } from '../fixtures/handlers';
import { bigCommunityScenario } from '../fixtures/scenarios';
import { withHangingEndpoint } from '../fixtures/edge/states';

type Action =
  | { fill: Record<string, string> }
  | { press: string }
  | { blur: string[] }
  | { scrollEnd: true };

const wait = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

/** Fills, presses and leaves fields in order, waiting for each control to be on screen. */
function Journey({ actions }: { actions: readonly Action[] }): null {
  useEffect(() => {
    let cancelled = false;

    const input = (name: string) =>
      document.querySelector<HTMLInputElement | HTMLTextAreaElement>(
        `input[name="${name}"], textarea[name="${name}"]`,
      );
    const button = (label: string) =>
      Array.from(document.querySelectorAll('button')).find(
        (candidate) => candidate.textContent?.trim() === label,
      );
    const waitFor = async <T,>(read: () => T | null | undefined): Promise<T | null> => {
      const started = Date.now();
      while (!cancelled && Date.now() - started < 5000) {
        const value = read();
        if (value) return value;
        await wait(100);
      }
      return null;
    };

    void (async () => {
      for (const action of actions) {
        if (cancelled) return;
        if ('fill' in action) {
          for (const [name, value] of Object.entries(action.fill)) {
            const field = await waitFor(() => input(name));
            if (!field) return;
            const prototype =
              field instanceof HTMLTextAreaElement
                ? HTMLTextAreaElement.prototype
                : HTMLInputElement.prototype;
            const setter = Object.getOwnPropertyDescriptor(prototype, 'value')?.set;
            setter?.call(field, value);
            field.dispatchEvent(new Event('input', { bubbles: true }));
            await wait(40);
          }
          await wait(120);
        } else if ('scrollEnd' in action) {
          // The card scrolls inside the frame: show the bottom, where Back and the actions are.
          document.querySelectorAll<HTMLElement>('*').forEach((element) => {
            if (element.scrollHeight > element.clientHeight + 1) element.scrollTop = element.scrollHeight;
          });
          window.scrollTo(0, document.body.scrollHeight);
          await wait(150);
        } else if ('blur' in action) {
          for (const name of action.blur) {
            const field = input(name);
            field?.focus();
            field?.blur();
            await wait(60);
          }
        } else {
          const target = await waitFor(() => button(action.press));
          if (!target) return;
          target.click();
          await wait(250);
        }
      }
    })();

    return () => {
      cancelled = true;
    };
  }, [actions]);
  return null;
}

const START: Action = { press: "Let's get started" };
const ADMIN: readonly Action[] = [START];
const INSTANCE: readonly Action[] = [
  START,
  {
    fill: {
      adminUsername: 'admin',
      adminPassword: 'correct-horse',
      confirmPassword: 'correct-horse',
      adminEmail: 'admin@example.com',
    },
  },
  { press: 'Continue' },
];
const COMMUNITY: readonly Action[] = [
  ...INSTANCE,
  { fill: { instanceName: 'Acme Corp Chat', instanceDescription: 'Where we talk.' } },
  { press: 'Continue' },
];
const DONE: readonly Action[] = [...COMMUNITY, { press: 'Continue' }];

const STATUS: OnboardingStatusDto = {
  needsSetup: true,
  hasUsers: false,
  setupTokenRequired: true,
};

const statusHandler = (status: Partial<OnboardingStatusDto>): HttpHandler =>
  http.get('/api/onboarding/status', () =>
    HttpResponse.json({ ...STATUS, ...status } satisfies OnboardingStatusDto),
  );

const statusFailed = http.get('/api/onboarding/status', () =>
  HttpResponse.json(
    { statusCode: 500, message: 'Internal server error', error: 'Internal Server Error' },
    { status: 500 },
  ),
);

const setupFailed = http.post('/api/onboarding/setup', () =>
  HttpResponse.json(
    { statusCode: 500, message: 'Internal server error', error: 'Internal Server Error' },
    { status: 500 },
  ),
);

const setupTokenRefused = http.post('/api/onboarding/setup', () =>
  HttpResponse.json(
    { statusCode: 409, message: 'Invalid setup token', error: 'Conflict' },
    { status: 409 },
  ),
);

interface StoryOptions {
  mode?: ModeName;
  status?: Partial<OnboardingStatusDto>;
  /** Replaces the status request: the loading and failed states. */
  statusRequest?: HttpHandler;
  setup?: HttpHandler;
  actions?: readonly Action[];
}

function story({
  mode = 'dark',
  status,
  statusRequest,
  setup,
  actions = [],
}: StoryOptions = {}): LadleStoryComponent {
  const Screen: LadleStoryComponent = () => (
    <PublicShell path="/onboarding">
      <KitFrameStage mode={mode}>
        <OnboardingScreen />
      </KitFrameStage>
      {actions.length > 0 && <Journey actions={actions} />}
    </PublicShell>
  );
  Screen.msw = [
    // Always a first-run status: the scenario's default says setup is done, which redirects to sign-in.
    statusRequest ?? statusHandler(status ?? {}),
    ...(setup ? [setup] : []),
    ...makeHandlers(bigCommunityScenario),
  ];
  return Screen;
}

/** Step 1: what the instance offers, and Let's get started. */
export const OnboardingWelcome = story();

/** Step 2: the admin account's fields, before anything is typed. */
export const OnboardingAdminAccount = story({ actions: ADMIN });

/** Step 2 with an invalid username, password and email, after leaving each field. */
export const OnboardingAdminFieldErrors = story({
  actions: [
    ...ADMIN,
    { fill: { adminUsername: 'a', adminPassword: 'short', adminEmail: 'not-an-email' } },
    { blur: ['adminUsername', 'adminPassword', 'adminEmail'] },
    { scrollEnd: true },
  ],
});

/** Step 3: the instance's name and optional description. */
export const OnboardingInstance = story({ actions: INSTANCE });

/** Step 4: the default community and the channels the server will create. */
export const OnboardingCommunity = story({ actions: COMMUNITY });

/** Step 5: the summary and the setup token the operator pastes. */
export const OnboardingDone = story({ actions: DONE });

const LONG_NAMES: readonly Action[] = [
  ...[...INSTANCE.slice(0, 3)],
  {
    fill: {
      instanceName: 'The Extraordinarily Long Instance Name Of A Very Large International Organisation',
      instanceDescription:
        'Supercalifragilisticexpialidocious_unbroken_description_that_has_no_spaces_at_all_to_wrap_on_a_narrow_phone',
    },
  },
  { press: 'Continue' },
  {
    fill: {
      defaultCommunityName: 'Community_With_An_Unbroken_Name_That_Keeps_Going_And_Going_And_Going',
    },
  },
  { press: 'Continue' },
  { scrollEnd: true },
];

/** Long instance, description and community names: the done step must wrap, not overflow. */
export const OnboardingLongNames = story({ actions: LONG_NAMES });

/** The setup request failed: the server's message stays on the step, with the token. */
export const OnboardingSetupFailed = story({
  setup: setupFailed,
  actions: [...DONE, { fill: { setupToken: 'secret-token' } }, { press: 'Complete setup' }, { scrollEnd: true }],
});

/** The pasted token does not match: the classic explanation says where the live one is. */
export const OnboardingInvalidSetupToken = story({
  setup: setupTokenRefused,
  actions: [...DONE, { fill: { setupToken: 'wrong-token' } }, { press: 'Complete setup' }, { scrollEnd: true }],
});

/** The status is still loading: a spinner in the card. */
export const OnboardingLoading = story({
  statusRequest: withHangingEndpoint('get', '/api/onboarding/status'),
});

/** The status request failed: the message and Retry. */
export const OnboardingStatusError = story({ statusRequest: statusFailed });

/** The server neither requires nor sends a token: the classic missing-token message. */
export const OnboardingMissingToken = story({
  status: { setupTokenRequired: false },
});

/** The screen in the light theme. */
export const OnboardingLight = story({ mode: 'light' });
