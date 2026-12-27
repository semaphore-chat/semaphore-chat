/**
 * The Lounge's forgot-password screen (shell/lounge/auth/ForgotPasswordScreen.tsx) on the real kit:
 * the form, the "Check your email" answer, the throttle, a failed request, a server with password
 * reset off, and the light theme.
 */
import { http, HttpResponse, type HttpHandler } from 'msw';
import { MAX_MESSAGE_LENGTH } from '@semaphore-chat/shared';
import type { PublicSettingsResponseDto } from '../../api-client/types.gen';
import { ForgotPasswordScreen } from '../../shell/lounge/auth/ForgotPasswordScreen';
import type { ModeName } from '../../theme/derive/derivePalette';
import type { LadleStoryComponent } from '../fixtures/screenStory';
import { AutoFill, type AutoFillProps } from '../fixtures/AutoFill';
import { PublicShell } from '../fixtures/PublicShell';
import { KitFrameStage } from '../fixtures/kitStory';
import { makeHandlers } from '../fixtures/handlers';
import { bigCommunityScenario } from '../fixtures/scenarios';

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

interface StoryOptions {
  mode?: ModeName;
  settings?: Partial<PublicSettingsResponseDto>;
  forgot?: HttpHandler;
  fill?: AutoFillProps;
}

function story({ mode = 'dark', settings, forgot, fill }: StoryOptions = {}): LadleStoryComponent {
  const Screen: LadleStoryComponent = () => (
    <PublicShell path="/forgot-password">
      <KitFrameStage mode={mode}>
        <ForgotPasswordScreen />
      </KitFrameStage>
      {fill && <AutoFill {...fill} />}
    </PublicShell>
  );
  Screen.msw = [
    ...(forgot ? [forgot] : []),
    publicSettings(settings ?? {}),
    ...makeHandlers(bigCommunityScenario),
  ];
  return Screen;
}

const EMAIL = { email: 'someone@example.com' };

/** The form: one email field, "Send reset link", and the way back to signing in. */
export const ForgotPassword = story();

/** The server accepted the request: the same answer any address gets. */
export const CheckYourEmail = story({
  forgot: http.post('/api/auth/forgot-password', () => HttpResponse.json({ message: 'ok' })),
  fill: { submit: 'Send reset link', fields: EMAIL },
});

/** Too many reset emails for this address: wait. */
export const TooManyRequests = story({
  forgot: http.post('/api/auth/forgot-password', () =>
    HttpResponse.json({ statusCode: 429, message: 'slow down' }, { status: 429 }),
  ),
  fill: { submit: 'Send reset link', fields: EMAIL },
});

/** The request never reached the server. */
export const ServerUnreachable = story({
  forgot: http.post('/api/auth/forgot-password', () => HttpResponse.error()),
  fill: { submit: 'Send reset link', fields: EMAIL },
});

/** Password reset is off on this server (no SMTP configured): an admin has to set it up. */
export const PasswordResetOff = story({ settings: { passwordResetEnabled: false } });

/** The screen in the light theme. */
export const Light = story({ mode: 'light' });
