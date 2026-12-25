/**
 * The Lounge's desktop sign-in screen (shell/lounge/auth/DesktopLoginScreen.tsx) on the real kit:
 * the confirm card with its warning, the account still loading, the two refusals the server can send,
 * a link that cannot work, the hand-over, the cancelled state, a long account name and the light theme,
 * and the same card for the Android app's link (`return=android`), with its "Return to the app".
 *
 * The failure stories submit the real form against the mock server's refusal, so the alert is the one
 * the app shows, not a fixture.
 */
import { Route, Routes } from 'react-router-dom';
import { http, HttpResponse, type HttpHandler } from 'msw';
import { DesktopLoginScreen } from '../../shell/lounge/auth/DesktopLoginScreen';
import type { DesktopLoginPhase } from '../../data/desktopLogin';
import type { ModeName } from '../../theme/derive/derivePalette';
import type { LadleStoryComponent } from '../fixtures/screenStory';
import { AutoFill } from '../fixtures/AutoFill';
import { AuthenticatedShell } from '../fixtures/AuthenticatedShell';
import { PublicShell } from '../fixtures/PublicShell';
import { KitFrameStage } from '../fixtures/kitStory';
import { makeHandlers } from '../fixtures/handlers';
import { buildScenario } from '../fixtures/builder';
import type { Scenario } from '../fixtures/types';
import { bigCommunityScenario } from '../fixtures/scenarios';
import { withHangingEndpoint } from '../fixtures/edge/states';
import { CleanTab } from '../fixtures/oidc';
import { oidcSettings } from '../fixtures/oidcSettings';
import { saveApproval } from '../../data/oidc';

const LINK = `/desktop-login?challenge=${'c'.repeat(43)}&state=${'s'.repeat(43)}&port=51234`;

const ANDROID_LINK = `/desktop-login?challenge=${'c'.repeat(43)}&state=${'s'.repeat(43)}&return=android`;

const approved: HttpHandler = http.post('/api/auth/desktop/authorize', () =>
  HttpResponse.json({ code: 'k'.repeat(43), expiresInSeconds: 60 }),
);

const approveRefused = (status: number): HttpHandler =>
  http.post('/api/auth/desktop/authorize', () =>
    // The server's text deliberately differs from the fixed copy the screen shows.
    HttpResponse.json({ statusCode: status, message: 'Request failed' }, { status }),
  );

const longNameScenario = buildScenario({
  seed: 'desktop-login-long-name',
  meOverrides: {
    displayName: 'Maximiliana Wolfeschlegelsteinhausenbergerdorff the Third',
    username: 'maximiliana_wolfeschlegelsteinhausenbergerdorff',
  },
});

interface StoryOptions {
  mode?: ModeName;
  scenario?: Scenario;
  /** The route the card opens on: the broken-link story replaces the query. */
  search?: string;
  /** Replaces the account request: the loading state. */
  profileRequest?: HttpHandler;
  approve?: HttpHandler;
  /** Fills the password once the card is up and submits it: the refusal stories. */
  fill?: boolean;
  /** The submit button `fill` presses: the app the link is for. */
  submit?: string;
  initialPhase?: DesktopLoginPhase;
  initialPassword?: string;
}

function story({
  mode = 'dark',
  scenario = bigCommunityScenario,
  search = LINK,
  profileRequest,
  approve,
  fill,
  submit = 'Sign in to the desktop app',
  initialPhase,
  initialPassword,
}: StoryOptions = {}): LadleStoryComponent {
  const Screen: LadleStoryComponent = () => (
    <PublicShell path={search}>
      <KitFrameStage mode={mode}>
        {/* The real route is inside AuthGate: the screen's sign-out needs VoiceProvider. */}
        <AuthenticatedShell>
          <Routes>
            <Route
              path="/desktop-login"
              element={
                <DesktopLoginScreen
                  redirect={() => {}}
                  initialPhase={initialPhase}
                  initialPassword={initialPassword}
                />
              }
            />
          </Routes>
        </AuthenticatedShell>
      </KitFrameStage>
      {fill && (
        <AutoFill fields={{ password: 'correct horse' }} submit={submit} />
      )}
    </PublicShell>
  );
  Screen.msw = [
    ...(approve ? [approve] : []),
    ...(profileRequest ? [profileRequest] : []),
    ...makeHandlers(scenario),
  ];
  return Screen;
}

/** The confirm card: who the app signs in as, the warning, the password, sign in and cancel. */
export const DesktopLoginConfirm = story();

/** A long display name and username wrap inside the column (phone width too). */
export const DesktopLoginLongName = story({ scenario: longNameScenario });

/** The account is still loading: a spinner where the account line goes. */
export const DesktopLoginLoadingAccount = story({
  profileRequest: withHangingEndpoint('get', '/api/users/profile'),
});

/** A damaged or incomplete link: nothing to approve. */
export const DesktopLoginBrokenLink = story({
  search: '/desktop-login?state=abc&port=1',
});

/** The account password is asked for again, and this one was wrong. */
export const DesktopLoginWrongPassword = story({
  approve: approveRefused(403),
  fill: true,
});

/** The approval's session had ended: the screen's own copy, never the server's text. */
export const DesktopLoginApproveFailed = story({
  approve: approveRefused(401),
  fill: true,
});

/** After confirming: the browser is on its way back to the app. */
export const DesktopLoginHandingOver = story({ initialPhase: 'handing-over' });

/** Cancelled in the browser: the app stops waiting. */
export const DesktopLoginCancelled = story({ initialPhase: 'cancelled' });

/** The screen in the light theme. */
export const DesktopLoginLight = story({ mode: 'light' });

const android = (options: StoryOptions = {}) =>
  story({ search: ANDROID_LINK, submit: 'Sign in to the Android app', ...options });

/** The Android app's link: the same card, naming the Android app and the phone. */
export const DesktopLoginAndroidConfirm = android();

/** The Android card at phone width with a long account name. */
export const DesktopLoginAndroidLongName = android({ scenario: longNameScenario });

/**
 * Approved for the Android app: the browser was sent to the app, and "Return to the app" hands the
 * code over again if the app didn't open by itself.
 */
export const DesktopLoginAndroidReturnToApp = android({ approve: approved, fill: true });

/** A refusal for the Android app names it in the screen's own copy. */
export const DesktopLoginAndroidApproveFailed = android({ approve: approveRefused(500), fill: true });

/** Cancelled for the Android app: the app stops waiting; no way back is offered. */
export const DesktopLoginAndroidCancelled = android({ initialPhase: 'cancelled' });

const methods = (linked: boolean, hasPassword: boolean): HttpHandler =>
  http.get('/api/auth/methods', () =>
    HttpResponse.json({
      hasPassword,
      passwordSignIn: true,
      provider: { buttonText: 'Sign in with Authentik', linked, label: 'alice@example.com' },
    }),
  );

interface ProviderOptions {
  search?: string;
  linked?: boolean;
  hasPassword?: boolean;
  passwordSignIn?: boolean;
  /** Back from the provider with its yes. */
  confirmed?: boolean;
}

function providerStory({
  search = LINK,
  linked = true,
  hasPassword = true,
  passwordSignIn = true,
  confirmed,
}: ProviderOptions = {}): LadleStoryComponent {
  const Card = story({ search });
  const Screen: LadleStoryComponent = () => (
    <CleanTab
      seed={() => {
        if (confirmed) saveApproval('f'.repeat(43), 'c'.repeat(43));
      }}
    >
      <Card />
    </CleanTab>
  );
  Screen.msw = [oidcSettings({ passwordSignIn }), methods(linked, hasPassword), ...(Card.msw ?? [])];
  return Screen;
}

/** A linked account with a password: either proves it. */
export const DesktopLoginPasswordOrProvider = providerStory();

/** No password: the provider is the only proof. */
export const DesktopLoginProviderOnly = providerStory({ hasPassword: false });

/** Password sign-in off: the password is not offered, even to an account that has one. */
export const DesktopLoginPasswordSignInOff = providerStory({ passwordSignIn: false });

/** Back from the provider: one click, no password. */
export const DesktopLoginProviderConfirmed = providerStory({ confirmed: true });

/** No password and no connection to the provider: nothing to approve with. */
export const DesktopLoginNothingToProveWith = providerStory({ linked: false, hasPassword: false });

export const DesktopLoginAndroidPasswordOrProvider = providerStory({ search: ANDROID_LINK });

export const DesktopLoginAndroidProviderConfirmed = providerStory({ search: ANDROID_LINK, confirmed: true });
