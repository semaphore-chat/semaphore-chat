/**
 * The Lounge's registration screen (shell/lounge/auth/RegisterScreen.tsx) on the real kit: every
 * registration mode, the settings still loading or failed (invite-only), the field rules, the
 * server's refusal, and the light theme.
 */
import { http, HttpResponse, type HttpHandler } from 'msw';
import { MAX_MESSAGE_LENGTH } from '@semaphore-chat/shared';
import type { PublicSettingsResponseDto } from '../../api-client/types.gen';
import { RegisterScreen } from '../../shell/lounge/auth/RegisterScreen';
import type { ModeName } from '../../theme/derive/derivePalette';
import type { LadleStoryComponent } from '../fixtures/screenStory';
import { AutoFill, type AutoFillProps } from '../fixtures/AutoFill';
import { PublicShell } from '../fixtures/PublicShell';
import { KitFrameStage } from '../fixtures/kitStory';
import { makeHandlers } from '../fixtures/handlers';
import { bigCommunityScenario } from '../fixtures/scenarios';
import { withHangingEndpoint } from '../fixtures/edge/states';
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

const registrationRefused = http.post('/api/users', () =>
  HttpResponse.json({ message: 'Username is taken' }, { status: 400 }),
);

interface StoryOptions {
  mode?: ModeName;
  settings?: Partial<PublicSettingsResponseDto>;
  /** Replaces the settings request: the loading and failed states. */
  settingsRequest?: HttpHandler;
  register?: HttpHandler;
  fill?: AutoFillProps;
}

function story({ mode = 'dark', settings, settingsRequest, register, fill }: StoryOptions = {}): LadleStoryComponent {
  const Screen: LadleStoryComponent = () => (
    <PublicShell path="/register">
      <KitFrameStage mode={mode}>
        <RegisterScreen />
      </KitFrameStage>
      {fill && <AutoFill {...fill} />}
    </PublicShell>
  );
  Screen.msw = [
    ...(register ? [register] : []),
    ...(settingsRequest ? [settingsRequest] : settings ? [publicSettings(settings)] : []),
    ...makeHandlers(bigCommunityScenario),
  ];
  return Screen;
}

const VALID = {
  username: 'newcomer',
  email: 'newcomer@example.com',
  password: 'correct-horse',
  confirmPassword: 'correct-horse',
};

/** The default invite-only server: the invite code is required, with the helper. */
export const RegisterInviteOnly = story();

/** Open registration: the invite code is optional. */
export const RegisterOpen = story({ settings: { registrationMode: 'OPEN' } });

/** Registration closed: no form, and a way back to signing in. */
export const RegisterClosed = story({ settings: { registrationMode: 'CLOSED' } });

/** The public settings are still loading: a spinner in the card. */
export const RegisterLoading = story({
  settingsRequest: withHangingEndpoint('get', '/api/instance/settings/public'),
});

/** The settings request failed: the screen treats the server as invite-only. */
export const RegisterSettingsFailed = story({
  settingsRequest: http.get('/api/instance/settings/public', () =>
    HttpResponse.json({ message: 'boom' }, { status: 500 }),
  ),
});

/** The username and password rules and the mismatched confirmation, after leaving the fields. */
export const RegisterFieldErrors = story({
  fill: {
    blur: true,
    fields: {
      username: 'a',
      email: 'newcomer@example.com',
      password: 'short',
      confirmPassword: 'different',
    },
  },
});

/** The server refused the registration, with its own message. */
export const RegisterServerError = story({
  settings: { registrationMode: 'OPEN' },
  register: registrationRefused,
  fill: { submit: 'Register', fields: VALID },
});

/** The screen in the light theme. */
export const Light = story({ mode: 'light' });

/** A sign-in provider beside the form. */
export const RegisterWithProvider = story({ settingsRequest: oidcSettings({ registrationMode: 'OPEN' }) });

/** Password sign-in off: only the provider's button. */
export const RegisterProviderOnly = story({ settingsRequest: oidcSettings({ passwordSignIn: false }) });

/** Registration closed: the provider can still make accounts. */
export const RegisterClosedWithProvider = story({
  settingsRequest: oidcSettings({ registrationMode: 'CLOSED' }),
});
