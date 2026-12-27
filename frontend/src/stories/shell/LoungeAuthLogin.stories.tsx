/**
 * The Lounge's sign-in screen (shell/lounge/auth/LoginScreen.tsx) on the real kit: the default
 * form, every sign-out explanation, every failed sign-in's message, registration closed, password
 * reset off, a long instance name, the light theme, and the app-wide notices above the card
 * (offline, update available, install offer: auth/AuthBanners.tsx).
 *
 * The failure stories drive a real failed submit (the mock server refuses it), so the alert is the
 * one the app shows, not a fixture.
 */
import { KEYS_NOT_DELETED } from '../../data/e2eeDeviceWords';
import { useEffect } from 'react';
import { http, HttpResponse, type HttpHandler } from 'msw';
import { MAX_MESSAGE_LENGTH } from '@semaphore-chat/shared';
import type { PublicSettingsResponseDto } from '../../api-client/types.gen';
import { AuthBanners } from '../../shell/lounge/auth/AuthBanners';
import { LoginScreen } from '../../shell/lounge/auth/LoginScreen';
import { FireInstallPrompt, SignalUpdateAvailable, StartOffline } from '../fixtures/edge/states';
import type { LoginLocationState } from '../../data/auth';
import type { ModeName } from '../../theme/derive/derivePalette';
import type { LadleStoryComponent } from '../fixtures/screenStory';
import { PublicShell } from '../fixtures/PublicShell';
import { KitFrameStage } from '../fixtures/kitStory';
import { makeHandlers } from '../fixtures/handlers';
import { bigCommunityScenario } from '../fixtures/scenarios';
import { withHangingEndpoint } from '../fixtures/edge/states';
import { CleanTab } from '../fixtures/oidc';
import { oidcSettings } from '../fixtures/oidcSettings';

const SETTINGS: PublicSettingsResponseDto = {
  name: bigCommunityScenario.instanceName,
  registrationMode: 'INVITE_ONLY',
  maxFileSizeBytes: 25 * 1024 * 1024,
  attachmentTypeCaps: {
    imageBytes: 25 * 1024 * 1024,
    videoBytes: 500 * 1024 * 1024,
    audioBytes: 50 * 1024 * 1024,
    documentBytes: 100 * 1024 * 1024,
  },
  maxMessageLength: MAX_MESSAGE_LENGTH,
  gifSearchEnabled: false,
  passwordResetEnabled: true,
  desktopBrowserLogin: true,
  appBrowserLogin: true,
  deviceLinkNotes: true,
  apiLevel: 1,
  passwordSignIn: true,
  deviceLinkSignIn: true,
  encryptedDms: false,
  oidc: null,
};

const publicSettings = (overrides: Partial<PublicSettingsResponseDto>): HttpHandler =>
  http.get('/api/instance/settings/public', () =>
    HttpResponse.json({ ...SETTINGS, ...overrides } satisfies PublicSettingsResponseDto),
  );

const loginRefused = (status: number): HttpHandler =>
  http.post('/api/auth/login', () =>
    HttpResponse.json({ statusCode: status, message: 'refused' }, { status }),
  );

const loginUnreachable: HttpHandler = http.post('/api/auth/login', () => HttpResponse.error());

/** Fills the form once it is on the page and submits it, as a person would; the story shows the answer. */
function FillAndSubmitOnMount({ username, password }: { username: string; password: string }): null {
  useEffect(() => {
    let cancelled = false;
    const started = Date.now();
    const attempt = () => {
      if (cancelled) return;
      const user = document.querySelector<HTMLInputElement>('input[name="username"]');
      const secret = document.querySelector<HTMLInputElement>('input[name="password"]');
      const submit = Array.from(document.querySelectorAll('button')).find(
        (button) => button.textContent?.trim() === 'Sign in',
      );
      if (user && secret && submit) {
        const setter = Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, 'value')?.set;
        for (const [input, value] of [[user, username], [secret, password]] as const) {
          setter?.call(input, value);
          input.dispatchEvent(new Event('input', { bubbles: true }));
        }
        window.setTimeout(() => submit.click(), 50);
        return;
      }
      if (Date.now() - started < 4000) window.setTimeout(attempt, 100);
    };
    attempt();
    return () => {
      cancelled = true;
    };
  }, [username, password]);
  return null;
}

interface StoryOptions {
  mode?: ModeName;
  state?: LoginLocationState;
  settings?: Partial<PublicSettingsResponseDto>;
  login?: HttpHandler;
  /** Fills and submits the form on mount: the failed-sign-in stories. */
  fill?: { username: string; password: string };
  /** A browser state the banner row above the card tells about. */
  banner?: 'offline' | 'update' | 'install';
}

function story({ mode = 'dark', state, settings, login, fill, banner }: StoryOptions = {}): LadleStoryComponent {
  const Screen: LadleStoryComponent = () => (
    <PublicShell path="/login" state={state}>
      {/* Before the screen: the banner row reads the browser's state when it first renders. */}
      {banner === 'offline' && <StartOffline />}
      {banner === 'update' && <SignalUpdateAvailable />}
      {banner === 'install' && <FireInstallPrompt />}
      <KitFrameStage mode={mode}>
        <AuthBanners>
          <LoginScreen />
        </AuthBanners>
      </KitFrameStage>
      {fill && <FillAndSubmitOnMount username={fill.username} password={fill.password} />}
    </PublicShell>
  );
  Screen.msw = [
    ...(login ? [login] : []),
    ...(settings ? [publicSettings(settings)] : []),
    ...makeHandlers(bigCommunityScenario),
  ];
  return Screen;
}

const WRONG = { username: 'testuser', password: 'not-the-password' };

/** The form as it opens: the server's name, username, password, sign in, forgot, register. */
export const LoungeSignIn = story();

/** Signed out because the password was changed (a reset, or by an admin). */
export const SignedOutPasswordChanged = story({ state: { signOutReason: 'PASSWORD_CHANGED' } });

/** Signed out because an admin banned the account. */
export const SignedOutAccountBanned = story({ state: { signOutReason: 'ACCOUNT_BANNED' } });

/** Signed out because an admin deleted the account. */
export const SignedOutAccountDeleted = story({ state: { signOutReason: 'ACCOUNT_DELETED' } });

/** Signed out with "delete this device's keys", and they could not be deleted. */
export const SignedOutKeysNotDeleted = story({ state: { notice: KEYS_NOT_DELETED } });

/** A wrong username or password. */
export const WrongPassword = story({ login: loginRefused(401), fill: WRONG });

/** Too many attempts. */
export const TooManyAttempts = story({ login: loginRefused(429), fill: WRONG });

/** The request never reached the server. */
export const ServerUnreachable = story({ login: loginUnreachable, fill: WRONG });

/** The server failed. */
export const ServerError = story({ login: loginRefused(500), fill: WRONG });

/** Registration is closed on this server: no "Need an account? Register". */
export const RegistrationClosed = story({ settings: { registrationMode: 'CLOSED' } });

/** Password reset is off: no "Forgot your password?". */
export const PasswordResetOff = story({ settings: { passwordResetEnabled: false } });

/** Signing in with a code is switched off: no "Use a code". */
export const CodeSignInOff = story({ settings: { deviceLinkSignIn: false } });

/** A long instance name: the brand wraps inside the column. */
export const LongInstanceName = story({
  settings: { name: 'The Very Long Instance Name Of A Community That Will Not Fit On One Line' },
});

/** The screen in the light theme. */
export const Light = story({ mode: 'light' });

/** Sent here after registering, because the account's automatic sign-in did not happen. */
export const AccountCreated = story({ state: { notice: 'Account created. Sign in to continue.' } });

/** No network: the banner above the card says so. */
export const Offline = story({ banner: 'offline' });

/** A new web version is waiting: Reload applies it. */
export const UpdateAvailable = story({ banner: 'update' });

/** A phone browser that can install the app (the offer shows at any width in this story). */
export const InstallOffer = story({ banner: 'install' });

/** A story of the screen with a sign-in provider set up. */
function providerStory(msw: HttpHandler[], state?: LoginLocationState): LadleStoryComponent {
  const Screen: LadleStoryComponent = () => (
    <CleanTab>
      <PublicShell path="/login" state={state}>
        <KitFrameStage mode="dark">
          <LoginScreen />
        </KitFrameStage>
      </PublicShell>
    </CleanTab>
  );
  Screen.msw = [...msw, ...makeHandlers(bigCommunityScenario)];
  return Screen;
}

/** Password form and the provider's button. */
export const PasswordAndProvider = providerStory([oidcSettings()]);

/** Password sign-in off: only the provider's button. */
export const ProviderOnly = providerStory([oidcSettings({ passwordSignIn: false })]);

/** A long button text is cut with an ellipsis inside the card. */
export const ProviderLongButtonText = providerStory([
  oidcSettings({ buttonText: 'Sign in with the Example Cooperative Society single sign-on service' }),
]);

/** Auto launch, on the way to the provider. */
export const ProviderAutoLaunch = providerStory([
  oidcSettings({ autoLaunch: true }),
  withHangingEndpoint('post', '/api/auth/oidc/start'),
]);

/** Signed out for a reason: auto launch holds back. */
export const ProviderAutoLaunchHeldBack = providerStory([oidcSettings({ autoLaunch: true })], {
  signOutReason: 'PASSWORD_CHANGED',
});
