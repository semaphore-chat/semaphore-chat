/**
 * Back from the sign-in provider (shell/lounge/auth/OidcScreen.tsx): the first sign-in's choice of a
 * new or an existing account and its refusals, the yes for a link started in settings, the wait, and
 * every reason a sign-in can end with.
 */
import { http, HttpResponse, type HttpHandler } from 'msw';
import { ErrorCode } from '@semaphore-chat/shared';
import { OidcScreen } from '../../shell/lounge/auth/OidcScreen';
import { rememberAttempt } from '../../data/oidc';
import type { ModeName } from '../../theme/derive/derivePalette';
import type { LadleStoryComponent } from '../fixtures/screenStory';
import { AutoFill } from '../fixtures/AutoFill';
import { PublicShell } from '../fixtures/PublicShell';
import { KitFrameStage } from '../fixtures/kitStory';
import { makeHandlers } from '../fixtures/handlers';
import { bigCommunityScenario } from '../fixtures/scenarios';
import { withHangingEndpoint } from '../fixtures/edge/states';
import { CleanTab } from '../fixtures/oidc';
import { oidcSettings } from '../fixtures/oidcSettings';

const FLOW = 'f'.repeat(43);

const resolves = (body: object, status = 200): HttpHandler =>
  http.post('/api/auth/oidc/resolve', () => HttpResponse.json(body, { status }));

const refused = (path: string, status: number, errorCode?: ErrorCode): HttpHandler =>
  http.post(`/api/auth/oidc/${path}`, () =>
    HttpResponse.json({ statusCode: status, message: 'refused', errorCode }, { status }),
  );

const newAccount = (over: object = {}) =>
  resolves({
    status: 'newAccount',
    canCreate: true,
    suggestedUsername: 'alice',
    label: 'alice@example.com',
    emailInUse: false,
    ...over,
  });

interface StoryOptions {
  mode?: ModeName;
  search?: string;
  msw?: HttpHandler[];
  fill?: { fields: Record<string, string>; submit: string };
  app?: boolean;
}

function story({ mode = 'dark', search = `flow=${FLOW}`, msw = [], fill, app }: StoryOptions = {}): LadleStoryComponent {
  const Screen: LadleStoryComponent = () => (
    <CleanTab
      seed={() => {
        if (app) rememberAttempt(FLOW, { purpose: 'signIn', challenge: 'c'.repeat(43) });
      }}
    >
      <PublicShell path={`/oidc?${search}`}>
        <KitFrameStage mode={mode}>
          <OidcScreen />
        </KitFrameStage>
        {fill && <AutoFill fields={fill.fields} submit={fill.submit} />}
      </PublicShell>
    </CleanTab>
  );
  Screen.msw = [...msw, oidcSettings(), ...makeHandlers(bigCommunityScenario)];
  return Screen;
}

export const SigningIn = story({ msw: [withHangingEndpoint('post', '/api/auth/oidc/resolve')] });

export const NewAccount = story({ msw: [newAccount()] });

export const NewAccountLongLabel = story({
  msw: [newAccount({ label: 'maximiliana.wolfeschlegelsteinhausenbergerdorff@a-very-long-domain.example.com' })],
});

export const NameTaken = story({
  msw: [newAccount(), refused('create', 409, ErrorCode.USERNAME_TAKEN)],
  fill: { fields: { newUsername: 'alice' }, submit: 'Create account' },
});

export const EmailInUse = story({ msw: [newAccount({ emailInUse: true })] });

export const NoNewAccounts = story({ msw: [newAccount({ canCreate: false })] });

export const ExistingWrongPassword = story({
  msw: [newAccount({ canCreate: false }), refused('link-existing', 401)],
  fill: { fields: { username: 'alice', password: 'not-it' }, submit: 'Connect and sign in' },
});

export const ExistingAlreadyConnected = story({
  msw: [newAccount({ canCreate: false }), refused('link-existing', 409, ErrorCode.OIDC_ALREADY_LINKED)],
  fill: { fields: { username: 'alice', password: 'correct horse' }, submit: 'Connect and sign in' },
});

export const ConfirmLink = story({
  msw: [
    resolves({ status: 'confirmLink', label: 'alice@example.com' }),
    http.post('/api/auth/refresh', () => HttpResponse.json({ accessToken: 'story-token' })),
  ],
});

export const ErrorExpired = story({ search: `error=${ErrorCode.OIDC_FLOW_EXPIRED}` });
export const ErrorTurnedOff = story({ search: `error=${ErrorCode.OIDC_OFF}` });
export const ErrorProviderFailed = story({ search: `error=${ErrorCode.OIDC_PROVIDER_FAILED}` });
export const ErrorBanned = story({ msw: [refused('resolve', 401, ErrorCode.ACCOUNT_BANNED)] });
export const ErrorServer = story({ msw: [refused('resolve', 500)] });
export const ErrorDuringAppSignIn = story({
  search: `flow=${FLOW}&error=${ErrorCode.OIDC_PROVIDER_FAILED}`,
  app: true,
});

export const Light = story({ mode: 'light', msw: [newAccount()] });
